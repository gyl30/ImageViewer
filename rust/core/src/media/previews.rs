use super::{Decoder, FileVersion, Frame, RgbaImage, Source, play, preview_versioned};
use crate::worker::{Results, Worker};
use lru::LruCache;
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::Ordering,
        mpsc::{self, SyncSender, TryRecvError},
    },
    thread,
};

const CACHE_BYTES: usize = 256 << 20;
const PREFETCH_BYTES: u64 = 64 << 20;

pub type SharedFrame = Frame<Arc<RgbaImage>>;

impl From<Frame> for SharedFrame {
    fn from(frame: Frame) -> Self {
        Frame {
            pixels: Arc::new(frame.pixels),
            delay: frame.delay,
            status: frame.status,
        }
    }
}

struct Cache {
    entries: LruCache<PathBuf, (FileVersion, SharedFrame)>,
    bytes: usize,
    limit: usize,
}

impl Cache {
    fn new(limit: usize) -> Self {
        Self {
            entries: LruCache::new(NonZeroUsize::new(32).unwrap()),
            bytes: 0,
            limit,
        }
    }

    fn get(&mut self, path: &Path, version: FileVersion) -> Option<SharedFrame> {
        let (stored, frame) = self.entries.get(path)?;
        (*stored == version).then(|| frame.clone())
    }

    fn insert(&mut self, path: PathBuf, version: FileVersion, frame: SharedFrame) {
        let size = frame.pixels.as_raw().capacity();
        if frame.delay.is_some() || size > self.limit {
            return;
        }
        self.bytes += size;
        if let Some((_, (_, old))) = self.entries.push(path, (version, frame)) {
            self.bytes -= old.pixels.as_raw().capacity();
        }
        while self.bytes > self.limit {
            let (_, (_, old)) = self.entries.pop_lru().unwrap();
            self.bytes -= old.pixels.as_raw().capacity();
        }
    }
}

pub struct PreviewStream {
    frames: Option<Results<Result<SharedFrame, String>>>,
    loading: Arc<OnceLock<FileVersion>>,
}

impl PreviewStream {
    pub fn loading_version(&self) -> Option<FileVersion> {
        self.loading.get().copied()
    }

    pub fn pending(&self) -> bool {
        self.frames.is_some()
    }

    pub fn try_recv(&mut self) -> Result<Result<SharedFrame, String>, TryRecvError> {
        let frames = self.frames.as_ref().ok_or(TryRecvError::Empty)?;
        let result = frames.messages.try_recv();
        if !matches!(
            &result,
            Err(TryRecvError::Empty) | Ok(Ok(Frame { delay: Some(_), .. }))
        ) {
            self.frames = None;
        }
        result
    }
}

struct Prefetch {
    path: PathBuf,
    active: Weak<OnceLock<FileVersion>>,
    cache: Weak<Mutex<Cache>>,
}

impl Prefetch {
    fn run(self) -> Option<()> {
        let path = &self.path;
        self.active.upgrade()?;
        let version = FileVersion::read(path)?;
        if version.bytes > PREFETCH_BYTES
            || self
                .cache
                .upgrade()?
                .lock()
                .unwrap()
                .get(path, version)
                .is_some()
        {
            return None;
        }
        use image::ImageFormat::{Bmp, Jpeg, Png, WebP};
        let mut input = BufReader::new(File::open(path).ok()?);
        if !matches!(
            image::guess_format(input.fill_buf().ok()?),
            Ok(Jpeg | Png | Bmp | WebP)
        ) {
            return None;
        }
        let source = Source::from_input(path, input).ok()?;
        let (w, h) = source.size;
        if matches!(source.decoder, Decoder::Animation(..))
            || u64::from(w) * u64::from(h) > PREFETCH_BYTES / 4
        {
            return None;
        }
        self.active.upgrade()?;
        play(path, version, u32::MAX, source, |frame| {
            if self.active.upgrade().is_some()
                && let Some(cache) = self.cache.upgrade()
            {
                cache
                    .lock()
                    .unwrap()
                    .insert(path.clone(), version, frame.into());
            }
            false
        })
        .ok()
    }
}

pub struct PreviewDecoder {
    worker: Worker,
    prefetch: SyncSender<Prefetch>,
    cache: Arc<Mutex<Cache>>,
}

impl PreviewDecoder {
    pub fn new() -> io::Result<Self> {
        let (prefetch, rx) = mpsc::sync_channel::<Prefetch>(0);
        thread::Builder::new()
            .name("prefetch".into())
            .spawn(move || {
                for request in rx {
                    request.run();
                }
            })?;
        Ok(Self {
            worker: Worker::new("preview")?,
            prefetch,
            cache: Arc::new(Mutex::new(Cache::new(CACHE_BYTES))),
        })
    }

    pub fn clear(&mut self) {
        self.cache = Arc::new(Mutex::new(Cache::new(CACHE_BYTES)));
    }

    pub fn start(
        &self,
        path: &Path,
        adjacent: Option<&Path>,
        wake: impl Fn() + Clone + Send + 'static,
    ) -> PreviewStream {
        let path = path.to_owned();
        let cache = Arc::downgrade(&self.cache);
        let active = Arc::new(OnceLock::new());
        let next = adjacent.map(|path| Prefetch {
            path: path.to_owned(),
            active: Arc::downgrade(&active),
            cache: cache.clone(),
        });
        let prefetch = self.prefetch.clone();
        let loading = Arc::downgrade(&active);
        let frames = self.worker.start(wake.clone(), move |stop, send| {
            let mut next = next;
            let mut show = |frame: SharedFrame| {
                let prefetch_allowed =
                    frame.delay.is_none() && frame.pixels.len() <= CACHE_BYTES / 2;
                let sent = send(Ok(frame));
                if sent
                    && prefetch_allowed
                    && let Some(next) = next.take()
                {
                    let _ = prefetch.try_send(next);
                }
                sent
            };
            let version = FileVersion::read(&path);
            let hit = version.and_then(|v| cache.upgrade()?.lock().unwrap().get(&path, v));
            if let Some(frame) = hit {
                show(frame);
                return;
            }
            if let (Some(version), Some(loading)) = (version, loading.upgrade()) {
                let _ = loading.set(version);
                wake();
            }
            let result = preview_versioned(&path, u32::MAX, version, |version, frame| {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                let frame = SharedFrame::from(frame);
                if frame.delay.is_none()
                    && let Some(cache) = cache.upgrade()
                {
                    cache
                        .lock()
                        .unwrap()
                        .insert(path.clone(), version, frame.clone());
                }
                show(frame)
            });
            if let Err(error) = result {
                send(Err(error));
            }
        });
        PreviewStream {
            frames: Some(frames),
            loading: active,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn frame(width: u32) -> SharedFrame {
        SharedFrame {
            pixels: Arc::new(RgbaImage::new(width, 1)),
            delay: None,
            status: String::new(),
        }
    }

    #[test]
    fn still_cache_evicts_by_pixel_bytes_and_recent_use() {
        let mut cache = Cache::new(12);
        let version = FileVersion {
            bytes: 100,
            modified: SystemTime::UNIX_EPOCH,
        };
        let a = Path::new("a");
        let b = Path::new("b");
        cache.insert(a.into(), version, frame(2));
        cache.insert(b.into(), version, frame(1));
        assert!(cache.get(a, version).is_some());
        cache.insert("c".into(), version, frame(1));
        assert!(cache.get(b, version).is_none());
        assert!(cache.get(a, version).is_some());
        cache.insert(a.into(), version, frame(1));
        cache.insert(b.into(), version, frame(1));
        cache.insert("oversize".into(), version, frame(4));
        assert!(cache.get(Path::new("oversize"), version).is_none());
        assert!(cache.get(Path::new("c"), version).is_some());
        assert!(
            cache
                .get(
                    a,
                    FileVersion {
                        bytes: 101,
                        ..version
                    }
                )
                .is_none()
        );
    }

    #[test]
    fn only_active_static_prefetch_is_reusable() {
        let cache = Arc::new(Mutex::new(Cache::new(CACHE_BYTES)));
        let active = Arc::new(OnceLock::new());
        let load = |name: &str, token: Weak<OnceLock<FileVersion>>| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tools/release/fixtures")
                .join(name);
            Prefetch {
                path: path.clone(),
                active: token,
                cache: Arc::downgrade(&cache),
            }
            .run();
            let version = FileVersion::read(&path).unwrap();
            cache.lock().unwrap().get(&path, version)
        };
        assert!(load("color.png", Weak::new()).is_none());
        assert!(load("color.gif", Arc::downgrade(&active)).is_none());
        assert!(load("corrupt.png", Arc::downgrade(&active)).is_none());
        let frame = load("color.png", Arc::downgrade(&active)).unwrap();
        assert_eq!(frame.pixels.dimensions(), (128, 96));
    }
}
