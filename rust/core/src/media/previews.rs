use super::{Decoder, FileVersion, Frame, RgbaImage, Source, play, preview_versioned};
use crate::worker::{Results, Worker};
use lru::LruCache;
use std::{
    io::{self, BufRead},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        mpsc::{self, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

const CACHE_BYTES: usize = 256 << 20;

fn available_memory() -> Option<u64> {
    let mut system = sysinfo::System::new();
    system.refresh_memory_specifics(sysinfo::MemoryRefreshKind::new().with_ram());
    if system.total_memory() == 0 {
        return None;
    }
    let mut available = system.available_memory();
    if let Some(group) = system.cgroup_limits() {
        available = available.min(group.free_memory);
    }
    Some(available)
}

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
    last_check: Option<Instant>,
}

impl Cache {
    fn new(limit: usize) -> Self {
        Self {
            entries: LruCache::new(NonZeroUsize::new(32).unwrap()),
            bytes: 0,
            limit,
            last_check: None,
        }
    }

    fn refresh_budget(&mut self, now: Instant, memory: impl FnOnce() -> Option<u64>) {
        if self
            .last_check
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(2))
        {
            return;
        }
        self.last_check = Some(now);
        self.limit = memory().map_or(CACHE_BYTES, |bytes| {
            (bytes / 8).min(CACHE_BYTES as u64) as usize
        });
        self.trim();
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
        self.trim();
    }

    fn trim(&mut self) {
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
        let budget = {
            let cache = self.cache.upgrade()?;
            let mut cache = cache.lock().unwrap();
            if cache.get(path, version).is_some() {
                return None;
            }
            (cache.limit / 4) as u64
        };
        if version.bytes > budget {
            return None;
        }
        self.active.upgrade()?;
        use image::ImageFormat::{Bmp, Jpeg, Png, WebP};
        let active = self.active.clone();
        let cache = self.cache.clone();
        let cancelled = move || active.strong_count() == 0 || cache.strong_count() == 0;
        let mut input = super::input::open(path, cancelled.clone()).ok()?;
        if !matches!(
            image::guess_format(input.fill_buf().ok()?),
            Ok(Jpeg | Png | Bmp | WebP)
        ) {
            return None;
        }
        let source = Source::from_input(path, input).ok()?;
        let (w, h) = source.size;
        if matches!(source.decoder, Decoder::Animation(..))
            || u64::from(w) * u64::from(h) > budget / 4
        {
            return None;
        }
        self.active.upgrade()?;
        play(path, version, u32::MAX, source, cancelled, |frame| {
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
        let frames = self.worker.start(wake.clone(), move |_, send| {
            let version = FileVersion::read(&path);
            let (limit, hit) = cache.upgrade().map_or((0, None), |cache| {
                let mut cache = cache.lock().unwrap();
                cache.refresh_budget(Instant::now(), available_memory);
                (cache.limit, version.and_then(|v| cache.get(&path, v)))
            });
            let mut next = next;
            let mut show = |frame: SharedFrame| {
                let prefetch_allowed = frame.delay.is_none() && frame.pixels.len() <= limit / 2;
                let sent = send(Ok(frame));
                if sent
                    && prefetch_allowed
                    && let Some(next) = next.take()
                {
                    let _ = prefetch.try_send(next);
                }
                sent
            };
            if let Some(frame) = hit {
                show(frame);
                return;
            }
            if let (Some(version), Some(loading)) = (version, loading.upgrade()) {
                let _ = loading.set(version);
                wake();
            }
            let cancelled = move || loading.strong_count() == 0;
            let result = preview_versioned(
                &path,
                u32::MAX,
                version,
                cancelled.clone(),
                |version, frame| {
                    if cancelled() {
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
                },
            );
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
    fn shrinking_budget_preserves_the_most_recent_preview_and_can_recover() {
        let mut cache = Cache::new(16);
        let version = FileVersion {
            bytes: 100,
            modified: SystemTime::UNIX_EPOCH,
        };
        let a = Path::new("a");
        let b = Path::new("b");
        cache.insert(a.into(), version, frame(2));
        cache.insert(b.into(), version, frame(2));
        let now = Instant::now();
        cache.refresh_budget(now, || Some(64));
        cache.refresh_budget(now + Duration::from_secs(1), || panic!("重复查询内存"));
        assert!(cache.get(a, version).is_none());
        assert!(cache.get(b, version).is_some());
        cache.refresh_budget(now + Duration::from_secs(2), || Some(0));
        assert!(cache.get(b, version).is_none());
        cache.refresh_budget(now + Duration::from_secs(4), || Some(u64::MAX));
        assert_eq!(cache.limit, CACHE_BYTES);
        cache.insert(a.into(), version, frame(3));
        assert!(cache.get(a, version).is_some());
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
        cache.lock().unwrap().limit = 128 * 96 * 4;
        assert!(load("color.png", Arc::downgrade(&active)).is_none());
        cache.lock().unwrap().limit = CACHE_BYTES;
        let frame = load("color.png", Arc::downgrade(&active)).unwrap();
        assert_eq!(frame.pixels.dimensions(), (128, 96));
    }
}
