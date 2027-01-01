use super::{
    Decoder, FileVersion, Frame, FrameExtent, PreviewTarget, RgbaImage, Source, jpeg::ScanIndex,
    play, preview_versioned,
};
use crate::worker::{Results, Worker};
use lru::LruCache;
use std::{
    io::{self, BufRead},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        mpsc::{self, Receiver, Sender, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

// 32 MiB 可同时容纳三张 1125 × 2436 的图片，方便回看上一张并预取下一张。
const HISTORY_BYTES: usize = 32 << 20;
const WORKING_BYTES: usize = 256 << 20;
const MAX_FRAME_BYTES: usize = WORKING_BYTES / 4;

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
            extent: frame.extent,
        }
    }
}

struct CachedFrame {
    version: FileVersion,
    frame: SharedFrame,
    index: Option<ScanIndex>,
}

impl CachedFrame {
    fn bytes(&self) -> usize {
        self.frame.pixels.as_raw().capacity() + self.index.as_ref().map_or(0, ScanIndex::bytes)
    }
}

struct Cache {
    entries: LruCache<PathBuf, CachedFrame>,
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
        self.limit = memory().map_or(WORKING_BYTES, |bytes| {
            (bytes / 8).min(WORKING_BYTES as u64) as usize
        });
        self.trim();
    }

    fn get(&mut self, path: &Path, version: FileVersion) -> Option<SharedFrame> {
        let entry = self.entries.get(path)?;
        if entry.version != version {
            return None;
        }
        if let Some(index) = &entry.index {
            index.activate();
        }
        Some(entry.frame.clone())
    }

    fn insert(&mut self, path: PathBuf, version: FileVersion, frame: SharedFrame) {
        let index = match frame.extent {
            FrameExtent::Overview {
                row_version: Some(_),
                ..
            } => ScanIndex::current(),
            _ => None,
        };
        let entry = CachedFrame {
            version,
            frame,
            index,
        };
        let size = entry.bytes();
        if entry.frame.delay.is_some() || size > self.limit.min(MAX_FRAME_BYTES) {
            return;
        }
        self.bytes += size;
        if let Some((_, old)) = self.entries.push(path, entry) {
            self.bytes -= old.bytes();
        }
        self.trim();
    }

    fn trim(&mut self) {
        // 超过历史预算的单张预取仍可交给前台，避免刚解码完又重读。
        while self.bytes > self.limit || (self.bytes > HISTORY_BYTES && self.entries.len() > 1) {
            let (_, old) = self.entries.pop_lru().unwrap();
            self.bytes -= old.bytes();
        }
    }
}

pub struct PreviewStream {
    frames: Option<Results<Result<SharedFrame, String>>>,
    loading: Arc<OnceLock<FileVersion>>,
    _prefetch_wait_sender: Option<Arc<Sender<bool>>>,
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

type PrefetchSlot = Arc<Mutex<Option<InFlight>>>;

struct InFlight {
    path: PathBuf,
    version: FileVersion,
    active: Weak<OnceLock<FileVersion>>,
    waiters: Vec<Weak<Sender<bool>>>,
}

struct PrefetchRegistration(PrefetchSlot);

impl Drop for PrefetchRegistration {
    fn drop(&mut self) {
        InFlight::finish(&self.0, true);
    }
}

struct PrefetchClaim {
    version: FileVersion,
    done: Receiver<bool>,
    _prefetch_keepalive: Arc<OnceLock<FileVersion>>,
}

impl InFlight {
    fn register(
        slot: &PrefetchSlot,
        path: &Path,
        version: FileVersion,
        active: &Weak<OnceLock<FileVersion>>,
    ) -> PrefetchRegistration {
        *slot.lock().unwrap() = Some(Self {
            path: path.to_owned(),
            version,
            active: active.clone(),
            waiters: Vec::new(),
        });
        PrefetchRegistration(slot.clone())
    }

    fn claim(&mut self, path: &Path) -> Option<(PrefetchClaim, Arc<Sender<bool>>)> {
        if self.path != path {
            return None;
        }
        let active = self.active.upgrade()?;
        let (tx, done) = mpsc::channel();
        let tx = Arc::new(tx);
        self.waiters.retain(|tx| tx.strong_count() > 0);
        self.waiters.push(Arc::downgrade(&tx));
        Some((
            PrefetchClaim {
                version: self.version,
                done,
                _prefetch_keepalive: active,
            },
            tx,
        ))
    }

    fn finish(slot: &PrefetchSlot, cache_valid: bool) {
        let job = slot.lock().unwrap().take();
        if let Some(job) = job {
            for tx in job.waiters.iter().filter_map(Weak::upgrade) {
                let _ = tx.send(cache_valid);
            }
        }
    }
}

struct Prefetch {
    path: PathBuf,
    selected: bool,
    target: PreviewTarget,
    active: Weak<OnceLock<FileVersion>>,
    cache: Weak<Mutex<Cache>>,
    slot: PrefetchSlot,
}

impl Prefetch {
    fn run(self) -> Option<()> {
        let path = &self.path;
        self.active.upgrade()?;
        let version = FileVersion::read(path)?;
        let budget = {
            let cache = self.cache.upgrade()?;
            let mut cache = cache.lock().unwrap();
            if self.selected {
                cache.refresh_budget(Instant::now(), available_memory);
            }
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
        let _registration = InFlight::register(&self.slot, path, version, &self.active);
        let mut source = Source::from_input(path, input).ok()?;
        let (w, h) = source.size;
        let scratch = match &mut source.decoder {
            Decoder::Animation(..) => return None,
            Decoder::Jpeg(decoder) => super::jpeg::coefficient_bytes(decoder)?,
            _ => 0,
        };
        let full_fits = u64::from(w) * u64::from(h) <= budget.saturating_sub(scratch) / 4;
        let target = if self.target == PreviewTarget::Fit
            && matches!(source.decoder, Decoder::Jpeg(_))
            && super::jpeg::supports_overview(source.size)
        {
            // 选中项可能不会打开。翻图时允许较大的底图，压缩数据也计入预算。
            let bytes = u64::from(w.div_ceil(8)) * u64::from(h.div_ceil(8)) * 4;
            if (self.selected && bytes > 2 << 20) || bytes > budget - version.bytes {
                return None;
            }
            if full_fits {
                PreviewTarget::Fit
            } else {
                PreviewTarget::OverviewOnly
            }
        } else if full_fits && self.target == PreviewTarget::Fit && source.fit_limit().is_some() {
            if self.selected {
                return None;
            }
            PreviewTarget::Fit
        } else if full_fits {
            PreviewTarget::Limit(u32::MAX)
        } else {
            return None;
        };
        self.active.upgrade()?;
        play(path, version, target, source, cancelled, |frame| {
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
    slot: PrefetchSlot,
    selection: Option<Arc<OnceLock<FileVersion>>>,
}

impl PreviewDecoder {
    pub fn new() -> io::Result<Self> {
        let (prefetch, rx) = mpsc::sync_channel::<Prefetch>(1);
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
            cache: Arc::new(Mutex::new(Cache::new(WORKING_BYTES))),
            slot: PrefetchSlot::default(),
            selection: None,
        })
    }

    pub(crate) fn prefetch_selection(&mut self, path: &Path, target: PreviewTarget) {
        let active = Arc::new(OnceLock::new());
        let request = Prefetch {
            path: path.to_owned(),
            selected: true,
            target,
            active: Arc::downgrade(&active),
            cache: Arc::downgrade(&self.cache),
            slot: self.slot.clone(),
        };
        if self.prefetch.try_send(request).is_ok() {
            self.selection = Some(active);
        }
    }

    pub(crate) fn cancel_selection(&mut self) {
        if self.selection.is_some() {
            self.clear();
        }
    }

    pub(crate) fn release_selection(&mut self) {
        self.selection = None;
    }

    pub fn clear(&mut self) {
        self.selection = None;
        self.cache = Arc::new(Mutex::new(Cache::new(WORKING_BYTES)));
        InFlight::finish(&self.slot, false);
        self.slot = PrefetchSlot::default();
    }

    pub fn start(
        &self,
        path: &Path,
        adjacent: Option<&Path>,
        wake: impl Fn() + Clone + Send + 'static,
    ) -> PreviewStream {
        self.start_for(path, adjacent, PreviewTarget::Limit(u32::MAX), wake)
    }

    pub(crate) fn start_for(
        &self,
        path: &Path,
        adjacent: Option<&Path>,
        target: PreviewTarget,
        wake: impl Fn() + Clone + Send + 'static,
    ) -> PreviewStream {
        let path = path.to_owned();
        let (claim, wait_sender) = self
            .slot
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|job| job.claim(&path))
            .unzip();
        let cache = Arc::downgrade(&self.cache);
        let active = Arc::new(OnceLock::new());
        let next = adjacent.map(|path| Prefetch {
            selected: false,
            target,
            path: path.to_owned(),
            active: Arc::downgrade(&active),
            cache: cache.clone(),
            slot: self.slot.clone(),
        });
        let prefetch = self.prefetch.clone();
        let loading = Arc::downgrade(&active);
        let frames = self.worker.start(wake.clone(), move |_, send| {
            let mut version = FileVersion::read(&path);
            let (limit, hit) = cache.upgrade().map_or((0, None), |cache| {
                let mut cache = cache.lock().unwrap();
                cache.refresh_budget(Instant::now(), available_memory);
                (cache.limit, version.and_then(|v| cache.get(&path, v)))
            });
            let readable = |frame: &SharedFrame| {
                (matches!(frame.extent, FrameExtent::Full) || target == PreviewTarget::Fit)
                    && std::fs::File::open(&path).is_ok()
            };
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
            if let Some(frame) = hit.filter(readable) {
                show(frame);
                return;
            }
            if let (Some(version), Some(loading)) = (version, loading.upgrade()) {
                let _ = loading.set(version);
                wake();
            }
            let cancelled = move || loading.strong_count() == 0;
            if let Some(claim) = claim
                && version == Some(claim.version)
            {
                let Ok(cache_valid) = claim.done.recv() else {
                    return;
                };
                if cancelled() {
                    return;
                }
                version = FileVersion::read(&path);
                if cache_valid
                    && let Some(cache) = cache.upgrade()
                    && let Some(frame) = version
                        .and_then(|v| cache.lock().unwrap().get(&path, v))
                        .filter(readable)
                {
                    show(frame);
                    return;
                }
            }
            let result = preview_versioned(
                &path,
                target,
                version,
                cancelled.clone(),
                |version, frame| {
                    if cancelled() {
                        return false;
                    }
                    let frame = SharedFrame::from(frame);
                    if frame.delay.is_none()
                        && !matches!(frame.extent, FrameExtent::Rows(_))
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
            _prefetch_wait_sender: wait_sender,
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
            extent: FrameExtent::Full,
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
    fn preview_history_makes_room_for_one_large_prefetch() {
        let mut cache = Cache::new(WORKING_BYTES);
        let version = FileVersion {
            bytes: 100,
            modified: SystemTime::UNIX_EPOCH,
        };
        let photo = frame(3 << 20);
        for name in ["a", "b", "c"] {
            cache.insert(name.into(), version, photo.clone());
        }
        assert!(cache.get(Path::new("a"), version).is_none());
        assert!(cache.get(Path::new("b"), version).is_some());
        assert!(cache.get(Path::new("c"), version).is_some());
        cache.insert("large".into(), version, frame(9 << 20));
        assert!(cache.get(Path::new("c"), version).is_none());
        assert!(cache.get(Path::new("large"), version).is_some());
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
        assert_eq!(cache.limit, WORKING_BYTES);
        cache.insert(a.into(), version, frame(3));
        assert!(cache.get(a, version).is_some());
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/release/fixtures")
            .join(name)
    }

    #[test]
    fn only_active_static_prefetch_is_reusable() {
        let cache = Arc::new(Mutex::new(Cache::new(WORKING_BYTES)));
        let active = Arc::new(OnceLock::new());
        let load = |name: &str, token: Weak<OnceLock<FileVersion>>| {
            let path = fixture(name);
            Prefetch {
                selected: false,
                target: PreviewTarget::Fit,
                path: path.clone(),
                active: token,
                cache: Arc::downgrade(&cache),
                slot: PrefetchSlot::default(),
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
        cache.lock().unwrap().limit = WORKING_BYTES;
        let frame = load("color.png", Arc::downgrade(&active)).unwrap();
        assert_eq!(frame.pixels.dimensions(), (128, 96));
    }

    #[test]
    fn prefetch_reuses_a_tall_jpeg_only_for_fit() {
        use crate::media::{Band, jpeg::tests::spectral_image_with_size};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("selected.jpg");
        // 用较窄的长图验证跨线程索引，避免调试构建整图解码超时。
        let size = (65, 8193);
        let data = spectral_image_with_size(1, size.0 as usize, size.1 as usize);
        std::fs::write(&path, &data).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let decoder = PreviewDecoder::new().unwrap();
        let active = Arc::new(OnceLock::new());
        let prepare = || {
            // 模拟 32 MiB 可用内存，单张预取预算为 1 MiB，只够缓存底图。
            decoder
                .cache
                .lock()
                .unwrap()
                .refresh_budget(Instant::now(), || Some(32 << 20));
            Prefetch {
                selected: true,
                target: PreviewTarget::Fit,
                path: path.clone(),
                active: Arc::downgrade(&active),
                cache: Arc::downgrade(&decoder.cache),
                slot: PrefetchSlot::default(),
            }
            .run()
        };
        prepare();
        let prepared = decoder.cache.lock().unwrap().get(&path, version).unwrap();
        assert_eq!(prepared.pixels.dimensions(), (9, 1025));
        let fit = receive(&decoder.start_for(&path, None, PreviewTarget::Fit, || {}));
        assert!(Arc::ptr_eq(&fit.pixels, &prepared.pixels));

        let band = Band {
            first: size.1 - 19,
            end: size.1,
            full: size.1,
        };
        let target = PreviewTarget::Rows { version, band };
        // 从另一线程取出底图后，图尾应该仍能在有限的解码行数内返回。
        let cache = decoder.cache.clone();
        thread::scope(|scope| {
            scope.spawn(|| {
                use crate::media::{input, jpeg};
                use std::sync::atomic::{AtomicUsize, Ordering};
                cache.lock().unwrap().get(&path, version).unwrap();
                let mut source = jpeg::open(input::open(&path, || false).unwrap()).unwrap();
                let polls = AtomicUsize::new(0);
                assert!(
                    jpeg::preview(&mut source, size, target, &|| {
                        polls.fetch_add(1, Ordering::Relaxed) >= 80
                    })
                    .is_some()
                );
            });
        });
        let detail = receive(&decoder.start_for(&path, None, target, || {}));
        assert_eq!(detail.pixels.dimensions(), (size.0, 19));
        let full = receive(&decoder.start(&path, None, || {}));
        assert_eq!(full.pixels.dimensions(), size);
        assert!(
            detail.pixels.as_raw() == &full.pixels.as_raw()[(band.first * size.0 * 4) as usize..]
        );

        std::fs::write(&path, &data[..data.len() / 2]).unwrap();
        prepare();
        let changed = FileVersion::read(&path).unwrap();
        assert!(decoder.cache.lock().unwrap().get(&path, changed).is_none());
    }

    const TIMEOUT: Duration = Duration::from_secs(3);

    fn open_during_prefetch(
        decoder: &PreviewDecoder,
        path: &Path,
        version: FileVersion,
    ) -> (PrefetchRegistration, PreviewStream) {
        let active = Arc::new(OnceLock::new());
        let job = InFlight::register(&decoder.slot, path, version, &Arc::downgrade(&active));
        let (tx, rx) = mpsc::channel();
        let stream = decoder.start(path, None, move || {
            let _ = tx.send(());
        });
        drop(active);
        rx.recv_timeout(TIMEOUT).unwrap();
        (job, stream)
    }

    #[track_caller]
    fn receive(stream: &PreviewStream) -> SharedFrame {
        stream
            .frames
            .as_ref()
            .unwrap()
            .messages
            .recv_timeout(TIMEOUT)
            .unwrap()
            .unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_selection_stays_hidden_when_returning_from_another_preview() {
        use std::{fs, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        fs::copy(fixture("color.png"), &path).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let mut decoder = PreviewDecoder::new().unwrap();
        decoder.prefetch_selection(&path, PreviewTarget::Fit);
        let deadline = Instant::now() + TIMEOUT;
        while decoder.cache.lock().unwrap().get(&path, version).is_none() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::File::open(&path).is_ok() {
            return;
        }
        for _ in 0..2 {
            let stream = decoder.start(&path, None, || {});
            decoder.release_selection();
            let result = stream
                .frames
                .as_ref()
                .unwrap()
                .messages
                .recv_timeout(TIMEOUT)
                .unwrap();
            assert!(result.is_err());
            let other = decoder.start(&fixture("color.bmp"), None, || {});
            assert_eq!(receive(&other).pixels.dimensions(), (128, 96));
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            receive(&decoder.start(&path, None, || {}))
                .pixels
                .dimensions(),
            (128, 96)
        );
    }

    #[test]
    fn opening_the_prefetched_version_reuses_the_same_pixels() {
        let decoder = PreviewDecoder::new().unwrap();
        let path = fixture("color.png");
        let version = FileVersion::read(&path).unwrap();
        let (job, stream) = open_during_prefetch(&decoder, &path, version);
        assert!(
            decoder
                .slot
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .active
                .upgrade()
                .is_some()
        );
        let prefetched = frame(2);
        decoder
            .cache
            .lock()
            .unwrap()
            .insert(path, version, prefetched.clone());
        drop(job);
        assert!(Arc::ptr_eq(&receive(&stream).pixels, &prefetched.pixels));
    }

    #[test]
    fn unsuccessful_prefetch_falls_back_to_loading_the_file() {
        let decoder = PreviewDecoder::new().unwrap();
        let path = fixture("color.png");
        let (job, stream) =
            open_during_prefetch(&decoder, &path, FileVersion::read(&path).unwrap());
        drop(job);
        assert_eq!(receive(&stream).pixels.dimensions(), (128, 96));
    }

    #[test]
    fn changed_file_bypasses_an_older_prefetch() {
        let decoder = PreviewDecoder::new().unwrap();
        let path = fixture("color.png");
        let mut old = FileVersion::read(&path).unwrap();
        old.bytes += 1;
        let (_job, stream) = open_during_prefetch(&decoder, &path, old);
        assert_eq!(receive(&stream).pixels.dimensions(), (128, 96));
    }

    #[test]
    fn replacing_a_file_while_waiting_discards_the_old_pixels() {
        let decoder = PreviewDecoder::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        std::fs::copy(fixture("color.png"), &path).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let (job, stream) = open_during_prefetch(&decoder, &path, version);
        decoder
            .cache
            .lock()
            .unwrap()
            .insert(path.clone(), version, frame(2));
        RgbaImage::new(5, 3).save(&path).unwrap();
        drop(job);
        assert_eq!(receive(&stream).pixels.dimensions(), (5, 3));
    }

    #[test]
    fn dropping_a_waiting_stream_unblocks_the_next_path() {
        let decoder = PreviewDecoder::new().unwrap();
        let path = fixture("color.png");
        let (_job, stream) =
            open_during_prefetch(&decoder, &path, FileVersion::read(&path).unwrap());
        let next = decoder.start(&fixture("color.bmp"), None, || {});
        drop(stream);
        assert_eq!(receive(&next).pixels.dimensions(), (128, 96));
    }

    #[test]
    fn clearing_during_prefetch_releases_the_waiter_without_reusing_the_cache() {
        let mut decoder = PreviewDecoder::new().unwrap();
        let path = fixture("color.png");
        let version = FileVersion::read(&path).unwrap();
        let (_job, stream) = open_during_prefetch(&decoder, &path, version);
        let old_cache = decoder.cache.clone();
        old_cache.lock().unwrap().insert(path, version, frame(2));
        decoder.clear();
        assert_eq!(receive(&stream).pixels.dimensions(), (128, 96));
        assert!(decoder.cache.lock().unwrap().entries.is_empty());
    }
}
