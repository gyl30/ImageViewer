use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::SystemTime,
};

use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use lru::LruCache;
use sha2::{Digest, Sha256};

use crate::{
    catalog::Photo,
    media,
    view::{Mode, View},
};
use emath::{Rect, Vec2, vec2};

const MEMORY_LIMIT: usize = 64 << 20;
const DISK_LIMIT: u64 = 128 << 20;
const FILE_LIMIT: usize = 1000;
// 第三个线程只接收不超过 4 MiB 的缩略图，避免三个长图解码器同时占用大块内存。
const WORKER_PIXELS: [u64; 3] = [u64::MAX, u64::MAX, 1024 * 1024];
const IN_FLIGHT: usize = 4;
const PREFETCH_LIMIT: u64 = MEMORY_LIMIT as u64 / 4;

#[derive(Clone, PartialEq, Eq)]
struct Request {
    generation: u64,
    path: PathBuf,
    width: u32,
    height: u32,
}

impl Request {
    fn missing<T>(
        photo: &Photo,
        target: u32,
        side: u32,
        generation: u64,
        tile: Option<&Tile<T>>,
    ) -> Option<Self> {
        let aspect = photo.height as f64 / photo.width as f64;
        let width = target
            .min(photo.width)
            .min(side)
            .min((side as f64 / aspect) as u32)
            .max(1);
        let height = ((u64::from(width) * u64::from(photo.height))
            .div_ceil(u64::from(photo.width.max(1))) as u32)
            .clamp(1, side);
        if tile.is_some_and(|t| width as f32 <= t.requested as f32 * 1.1) {
            return None;
        }
        Some(Self {
            generation,
            path: photo.path.clone(),
            width,
            height,
        })
    }

    fn cache_path(&self, dir: &Path, version: media::FileVersion) -> PathBuf {
        let nanos = match version.modified.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(delta) => delta.as_nanos() as i128,
            Err(delta) => -(delta.duration().as_nanos() as i128),
        };
        let mut hash = Sha256::new();
        hash.update(format!(
            "thumb-v7|{}|{}|{}|{}|{}|",
            self.width,
            self.height,
            version.bytes,
            nanos.div_euclid(1_000_000_000),
            nanos.rem_euclid(1_000_000_000)
        ));
        #[cfg(windows)]
        hash.update(self.path.to_string_lossy().replace('\\', "/"));
        #[cfg(not(windows))]
        hash.update(self.path.as_os_str().as_encoded_bytes());
        dir.join(format!("{}.thumb", hex::encode(hash.finalize())))
    }

    fn read_cached(&self, path: &Path) -> Option<RgbaImage> {
        let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
        if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
            return None;
        }
        let mut limits = Limits::default();
        limits.max_image_width = Some(self.width);
        limits.max_image_height = Some(self.height);
        limits.max_alloc = Some(MEMORY_LIMIT as u64);
        reader.limits(limits);
        Some(reader.decode().ok()?.into_rgba8())
    }
}

#[derive(Default)]
struct DiskCache {
    dir: Option<PathBuf>,
    usage: Mutex<Usage>,
    decoder: media::ThumbnailDecoder,
}

#[derive(Default)]
struct Usage {
    bytes: u64,
    files: usize,
}

impl DiskCache {
    fn process_pending(&self, queue: &Mutex<Queue>, max_pixels: u64) {
        loop {
            let mut jobs = queue.lock().unwrap();
            if jobs.pending.is_empty()
                && jobs.running.is_empty()
                && jobs.writing == 0
                && std::mem::take(&mut jobs.clear)
            {
                drop(jobs);
                self.prune(true);
                continue;
            }
            let Some((request, cancelled)) = jobs.start(max_pixels) else {
                break;
            };
            drop(jobs);
            let image = self.load(&request, &cancelled);
            let Some(done) = queue.lock().unwrap().finish(request, image) else {
                continue;
            };
            if let Some(wake) = done.wake {
                wake();
            }
            if let Some((path, pixels)) = done.write {
                let _ = self.write(&path, &pixels);
                queue.lock().unwrap().writing -= 1;
            }
        }
    }

    fn prune(&self, clear: bool) {
        let mut usage = self.usage.lock().unwrap();
        let Some(dir) = &self.dir else { return };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut files = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let hash = name.to_str()?.strip_suffix(".thumb")?;
                if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let meta = entry.metadata().ok()?;
                meta.is_file()
                    .then(|| (meta.modified().ok(), meta.len(), entry.path()))
            })
            .collect::<Vec<_>>();
        usage.bytes = files.iter().map(|f| f.1).sum();
        usage.files = files.len();
        if !clear && usage.bytes <= DISK_LIMIT && usage.files <= FILE_LIMIT {
            return;
        }
        files.sort_unstable_by_key(|f| f.0);
        for (_, bytes, path) in files {
            if !clear && usage.bytes <= DISK_LIMIT * 4 / 5 && usage.files <= FILE_LIMIT * 4 / 5 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                usage.files -= 1;
                usage.bytes -= bytes;
            }
        }
    }

    fn load(&self, request: &Request, cancelled: &Arc<AtomicBool>) -> Option<DecodedTile> {
        for _ in 0..2 {
            let version = media::FileVersion::read(&request.path)?;
            let cache = self
                .dir
                .as_ref()
                .map(|dir| request.cache_path(dir, version));
            let cached = cache.as_ref().and_then(|p| request.read_cached(p));
            let hit = cached.is_some();
            let image = cached.or_else(|| {
                let stop = cancelled.clone();
                self.decoder
                    .decode(&request.path, request.width, request.height, move || {
                        stop.load(Ordering::Relaxed)
                    })
            });
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            if media::FileVersion::read(&request.path)? != version {
                continue;
            }
            return image.map(|pixels| DecodedTile {
                version,
                pixels: Arc::new(pixels),
                store: cache.filter(|_| !hit),
            });
        }
        None
    }

    fn write(&self, path: &Path, image: &RgbaImage) -> io::Result<()> {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        image
            .write_to(&mut tmp, ImageFormat::Png)
            .map_err(io::Error::other)?;
        let mut usage = self.usage.lock().unwrap();
        let previous = fs::metadata(path).ok();
        let file = tmp.persist(path)?;
        usage.bytes = usage
            .bytes
            .saturating_sub(previous.as_ref().map_or(0, fs::Metadata::len))
            + file.metadata()?.len();
        usage.files += usize::from(previous.is_none());
        if usage.bytes > DISK_LIMIT || usage.files > FILE_LIMIT {
            drop(usage);
            self.prune(false);
        }
        Ok(())
    }
}

struct DecodedTile {
    version: media::FileVersion,
    pixels: Arc<RgbaImage>,
    store: Option<PathBuf>,
}

pub struct PreviewThumbnail<T> {
    pub texture: T,
    original: Vec2,
}

impl<T> PreviewThumbnail<T> {
    pub fn bounds(&self, viewport: Rect) -> Rect {
        let scale = View::default().scale(Mode::Fit, self.original, viewport.size());
        Rect::from_center_size(viewport.center(), self.original * scale)
    }
}

pub struct Tile<T> {
    version: Option<media::FileVersion>,
    requested: u32,
    pub texture: Option<T>,
    bytes: usize,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

struct Delivery {
    wake: Option<Wake>,
    write: Option<(PathBuf, Arc<RgbaImage>)>,
}

#[derive(Default)]
struct Queue {
    pending: Vec<Request>,
    running: Vec<(Request, Arc<AtomicBool>)>,
    ready: Vec<(Request, Option<DecodedTile>)>,
    wake: Option<Wake>,
    clear: bool,
    writing: usize,
}

impl Queue {
    fn replace(&mut self, requests: Vec<Request>) {
        for (request, cancel) in &self.running {
            if !requests.contains(request) {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        self.pending = requests;
    }

    fn start(&mut self, max_pixels: u64) -> Option<(Request, Arc<AtomicBool>)> {
        let job = (
            self.pending
                .iter()
                .find(|job| {
                    u64::from(job.width) * u64::from(job.height) <= max_pixels
                        && !self.running.iter().any(|(active, _)| active == *job)
                })?
                .clone(),
            Arc::new(AtomicBool::new(false)),
        );
        self.running.push(job.clone());
        Some(job)
    }

    fn finish(&mut self, request: Request, mut image: Option<DecodedTile>) -> Option<Delivery> {
        let index = self.running.iter().position(|(job, _)| *job == request)?;
        let (_, cancelled) = self.running.swap_remove(index);
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let index = self.pending.iter().position(|job| *job == request)?;
        self.pending.remove(index);
        // 界面可立即取图。清空缓存时等待已经交给工作线程的写入完成。
        let write = image
            .as_mut()
            .filter(|_| !self.clear)
            .and_then(|tile| Some((tile.store.take()?, Arc::clone(&tile.pixels))));
        self.writing += usize::from(write.is_some());
        self.ready.push((request, image));
        Some(Delivery {
            wake: self.wake.clone(),
            write,
        })
    }
}

pub struct Thumbnails<T> {
    generation: u64,
    queue: Arc<Mutex<Queue>>,
    signals: Vec<SyncSender<()>>,
    cache: LruCache<PathBuf, Tile<T>>,
    bytes: usize,
    visible_count: usize,
}

impl<T> Thumbnails<T> {
    pub fn new(dir: Option<PathBuf>) -> io::Result<Self> {
        let queue = Arc::new(Mutex::new(Queue::default()));
        let disk = Arc::new(DiskCache {
            dir,
            ..Default::default()
        });
        let mut signals = Vec::new();
        for (index, max_pixels) in WORKER_PIXELS.into_iter().enumerate() {
            let (signal, rx) = mpsc::sync_channel(1);
            let worker = queue.clone();
            let disk = disk.clone();
            thread::Builder::new()
                .name(format!("thumbnails-{index}"))
                .spawn(move || {
                    if index == 0 {
                        disk.prune(false);
                    }
                    for () in rx {
                        disk.process_pending(&worker, max_pixels);
                    }
                })?;
            signals.push(signal);
        }
        Ok(Self {
            generation: 0,
            queue,
            signals,
            cache: LruCache::unbounded(),
            bytes: 0,
            visible_count: 0,
        })
    }

    fn notify_workers(&self) {
        for signal in &self.signals {
            let _ = signal.try_send(());
        }
    }

    pub fn reset(&mut self) {
        self.generation += 1;
        self.bytes = 0;
        self.cache.clear();
        let mut queue = self.queue.lock().unwrap();
        queue.replace(Vec::new());
        queue.ready.clear();
        queue.wake = None;
    }

    pub fn clear(&mut self) {
        self.trim(true);
        let mut queue = self.queue.lock().unwrap();
        queue.clear = true;
        if queue.wake.is_none() {
            queue.replace(Vec::new());
            queue.ready.clear();
        }
        self.notify_workers();
    }

    pub fn busy(&self) -> bool {
        let queue = self.queue.lock().unwrap();
        queue.wake.is_some() && !(queue.pending.is_empty() && queue.ready.is_empty())
    }

    pub fn receive(&mut self, mut upload: impl FnMut(Arc<RgbaImage>) -> T) -> bool {
        let mut queue = self.queue.lock().unwrap();
        if queue.ready.is_empty() {
            return false;
        }
        let changed = queue.wake.is_some();
        let ready = std::mem::take(&mut queue.ready);
        drop(queue);
        for (job, decoded) in ready {
            let version = decoded.as_ref().map(|tile| tile.version);
            let pixels = decoded.map(|tile| tile.pixels);
            let bytes = pixels.as_ref().map_or(0, |p| p.len());
            let texture = pixels.map(&mut upload);
            if texture.is_none()
                && let Some(old) = self.cache.get_mut(&job.path)
            {
                old.requested = job.width;
                continue;
            }
            let tile = Tile {
                version,
                requested: job.width,
                texture,
                bytes,
            };
            self.bytes += tile.bytes;
            if let Some(old) = self.cache.put(job.path, tile) {
                self.bytes -= old.bytes;
            }
        }
        if !changed {
            self.trim(false);
        }
        changed
    }

    pub fn request(
        &mut self,
        photos: &[Photo],
        visible: &[usize],
        prefetch: &[usize],
        width: f32,
        side: u32,
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        let target = width.round().max(1.0) as u32;
        let mut requests = Vec::new();
        let mut visible_bytes = 0;
        for &i in visible {
            let photo = &photos[i];
            let tile = self.cache.get(&photo.path);
            visible_bytes += tile.map_or(0, |tile| tile.bytes);
            if requests.len() < IN_FLIGHT
                && let Some(request) = Request::missing(photo, target, side, self.generation, tile)
            {
                requests.push(request);
            }
        }
        self.visible_count = visible.len();
        self.trim(false);

        let wake = if requests.is_empty() {
            let mut budget =
                (MEMORY_LIMIT.saturating_sub(visible_bytes) as u64).min(PREFETCH_LIMIT);
            for &i in prefetch
                .iter()
                .take(FILE_LIMIT.saturating_sub(visible.len()))
            {
                if let Some(request) = Request::missing(
                    &photos[i],
                    target,
                    side,
                    self.generation,
                    self.tile(&photos[i]),
                ) {
                    let bytes = u64::from(request.width) * u64::from(request.height) * 4;
                    if bytes <= budget {
                        budget -= bytes;
                        requests.push(request);
                    }
                }
            }
            None
        } else {
            Some(Arc::new(wake) as Wake)
        };

        let mut queue = self.queue.lock().unwrap();
        queue.ready.retain(|(job, _)| requests.contains(job));
        requests.retain(|job| !queue.ready.iter().any(|(done, _)| job == done));
        let ready_without_wake = queue.wake.is_none() && !queue.ready.is_empty();
        queue.wake = wake.clone();
        if queue.pending != requests {
            queue.replace(requests);
            if !queue.pending.is_empty() {
                self.notify_workers();
            }
        }
        drop(queue);
        if ready_without_wake && let Some(wake) = wake {
            wake();
        }
    }

    fn trim(&mut self, clear: bool) {
        while self.cache.len() > self.visible_count
            && (clear || self.bytes > MEMORY_LIMIT || self.cache.len() > FILE_LIMIT)
        {
            if let Some((_, tile)) = self.cache.pop_lru() {
                self.bytes -= tile.bytes;
            }
        }
    }

    pub fn preview(&self, photo: &Photo, version: media::FileVersion) -> Option<PreviewThumbnail<T>>
    where
        T: Clone,
    {
        let tile = self.tile(photo)?;
        let original = vec2(photo.width as f32, photo.height as f32);
        if tile.version != Some(version)
            || photo.bytes != version.bytes
            || original.y > original.x * crate::layout::MAX_ASPECT
        {
            return None;
        }
        Some(PreviewThumbnail {
            texture: tile.texture.clone()?,
            original,
        })
    }

    pub fn tile(&self, photo: &Photo) -> Option<&Tile<T>> {
        self.cache.peek(&photo.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;

    fn photos(dir: &Path, count: usize) -> Vec<Photo> {
        (0..count)
            .map(|i| {
                let path = dir.join(format!("{i}.png"));
                let image = RgbaImage::from_pixel(16, 16, image::Rgba([i as u8, 0, 0, 255]));
                image.save(&path).unwrap();
                Photo {
                    path,
                    width: 16,
                    height: 16,
                    bytes: 0,
                }
            })
            .collect()
    }

    #[test]
    fn returning_to_a_cancelled_thumbnail_still_delivers_the_new_request() {
        let mut queue = Queue::default();
        let request = Request {
            generation: 1,
            path: "photo.jpg".into(),
            width: 160,
            height: 8000,
        };
        queue.replace(vec![request.clone()]);
        let (first, stop) = queue.start(u64::MAX).unwrap();
        queue.replace(vec![]);
        queue.replace(vec![request.clone()]);
        assert!(stop.load(Ordering::Relaxed));
        queue.finish(first, None);
        assert!(queue.ready.is_empty());

        let (retry, stop) = queue.start(u64::MAX).unwrap();
        queue.replace(vec![request]);
        assert!(!stop.load(Ordering::Relaxed));
        queue.finish(retry, None);
        assert_eq!(queue.ready.len(), 1);
        assert!(queue.pending.is_empty());
    }

    #[test]
    fn reordering_keeps_active_thumbnails_and_discards_stale_results() {
        let mut queue = Queue::default();
        let requests: Vec<_> = (0..3)
            .map(|i| Request {
                generation: 0,
                path: format!("{i}.png").into(),
                width: 12,
                height: 12,
            })
            .collect();
        queue.replace(requests[..2].to_vec());
        let (a, stop_a) = queue.start(u64::MAX).unwrap();
        let (b, stop_b) = queue.start(u64::MAX).unwrap();
        assert!(queue.start(u64::MAX).is_none());
        queue.replace(vec![requests[2].clone(), requests[0].clone()]);
        assert!(!stop_a.load(Ordering::Relaxed));
        assert!(stop_b.load(Ordering::Relaxed));
        queue.finish(b, None);
        let (c, _) = queue.start(u64::MAX).unwrap();
        assert!(queue.start(u64::MAX).is_none());
        queue.finish(c, None);
        queue.finish(a, None);
        let completed: Vec<_> = queue.ready.into_iter().map(|(r, _)| r.path).collect();
        assert_eq!(completed, [PathBuf::from("2.png"), PathBuf::from("0.png")]);
    }

    #[test]
    fn small_worker_skips_long_cards_without_removing_them() {
        let mut queue = Queue::default();
        let large = Request {
            generation: 0,
            path: "large.jpg".into(),
            width: 256,
            height: 4097,
        };
        let small = Request {
            path: "small.jpg".into(),
            height: 4096,
            ..large.clone()
        };
        queue.replace(vec![large.clone(), small.clone()]);
        let limit = *WORKER_PIXELS.iter().min().unwrap();
        assert_eq!(queue.start(limit).unwrap().0.path, small.path);
        assert!(queue.start(limit).is_none());
        assert_eq!(queue.start(u64::MAX).unwrap().0.path, large.path);
    }

    #[test]
    fn wake_precedes_disk_write_and_clear_waits_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let photo = photos(dir.path(), 1).pop().unwrap();
        let request = Request::missing::<()>(&photo, 16, 1024, 0, None).unwrap();
        let cached = request.cache_path(dir.path(), media::FileVersion::read(&photo.path).unwrap());
        let disk = Arc::new(DiskCache {
            dir: Some(dir.path().to_owned()),
            ..Default::default()
        });
        let queue = Arc::new(Mutex::new(Queue::default()));
        let worker = Arc::downgrade(&queue);
        let other = Arc::clone(&disk);
        let path = cached.clone();
        let wake = move || {
            let queue = worker.upgrade().unwrap();
            assert!(!path.exists());
            let mut jobs = queue.lock().unwrap();
            assert_eq!(jobs.ready.len(), 1);
            jobs.clear = true;
            drop(jobs);
            other.process_pending(&queue, u64::MAX);
            assert!(queue.lock().unwrap().clear);
        };
        queue.lock().unwrap().wake = Some(Arc::new(wake));
        queue.lock().unwrap().replace(vec![request]);
        disk.process_pending(&queue, u64::MAX);
        assert!(!queue.lock().unwrap().clear);
        assert!(!cached.exists());
    }

    #[test]
    fn jumping_replaces_queued_decodes_before_workers_resume() {
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let photos = photos(dir.path(), 5);
        let mut thumbs = Thumbnails::new(None).unwrap();
        let (tx, rx) = mpsc::channel();
        let timeout = Duration::from_secs(5);
        thumbs.request(&photos, &[0, 1, 2, 3], &[], 16., 1024, move || {
            let (resume, paused) = mpsc::channel();
            let _ = tx.send(resume);
            let _ = paused.recv_timeout(timeout);
        });
        let workers = WORKER_PIXELS.len();
        let resume: Vec<_> = (0..workers)
            .map(|_| rx.recv_timeout(timeout).unwrap())
            .collect();
        assert!(thumbs.receive(|image| image));
        let (done, ready) = mpsc::channel();
        thumbs.request(&photos, &[4], &[], 16., 1024, move || {
            let _ = done.send(());
        });
        for worker in resume {
            worker.send(()).unwrap();
        }
        ready.recv_timeout(timeout).unwrap();
        assert!(thumbs.receive(|image| image));
        let image = thumbs.tile(&photos[4]).unwrap().texture.as_ref().unwrap();
        assert_eq!(image.get_pixel(0, 0)[0], 4);
        assert!(rx.try_recv().is_err());
        assert!(photos[..workers].iter().all(|p| thumbs.tile(p).is_some()));
        assert!(photos[workers..4].iter().all(|p| thumbs.tile(p).is_none()));
        assert!(!thumbs.busy());
    }

    #[test]
    fn prefetch_waits_for_visible_tiles_and_does_not_wake_the_view() {
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().unwrap();
        let photos = photos(dir.path(), 2);
        let mut thumbs = Thumbnails::new(None).unwrap();
        let (tx, rx) = mpsc::channel();
        let wake = move || {
            let _ = tx.send(());
        };
        let timeout = Duration::from_secs(5);
        thumbs.request(&photos, &[0], &[1], 16., 1024, wake.clone());
        assert_eq!(rx.recv_timeout(timeout), Ok(()));
        assert!(thumbs.receive(|image| image));
        assert!(thumbs.tile(&photos[0]).unwrap().texture.is_some());
        assert!(thumbs.tile(&photos[1]).is_none());

        thumbs.request(&photos, &[0], &[1], 16., 1024, wake.clone());
        assert!(!thumbs.busy());
        let start = Instant::now();
        while thumbs.tile(&photos[1]).is_none() {
            assert!(!thumbs.receive(|image| image));
            assert!(start.elapsed() < timeout);
            thread::sleep(Duration::from_millis(1));
        }
        thumbs.request(&photos, &[1], &[], 16., 1024, wake);
        let image = thumbs.tile(&photos[1]).unwrap().texture.as_ref().unwrap();
        assert_eq!(image.get_pixel(0, 0)[0], 1);
        assert!(!thumbs.busy());
        assert!(rx.try_recv().is_err());
        thumbs.clear();
        assert!(thumbs.tile(&photos[0]).is_none());
        assert!(thumbs.tile(&photos[1]).is_some());
    }

    proptest! {
        #[test]
        fn thumbnail_versions_track_path_size_mtime_and_dimensions(
            width in 1u32..8192, height in 1u32..8192, bytes in 1u64..1_000_000,
            nanos in 1u64..1_000_000_000, generation in any::<u64>()
        ) {
            let root = Path::new("cache");
            let mut job = Request { generation, path: "a.png".into(), width, height };
            let delta = std::time::Duration::from_nanos(nanos);
            let version = media::FileVersion { bytes, modified: SystemTime::UNIX_EPOCH + delta };
            let key = job.cache_path(root, version);
            job.generation = generation.wrapping_add(1);
            prop_assert_eq!(&key, &job.cache_path(root, version));
            for changed in [
                media::FileVersion { bytes: bytes+1, ..version },
                media::FileVersion { modified: SystemTime::UNIX_EPOCH - delta, ..version },
                media::FileVersion { modified: version.modified + delta, ..version },
            ] {
                prop_assert_ne!(&key, &job.cache_path(root, changed));
            }
            job.width += 1;
            prop_assert_ne!(&key, &job.cache_path(root, version));
            job.width -= 1;
            job.height += 1;
            prop_assert_ne!(&key, &job.cache_path(root, version));
            job.height -= 1;
            job.path = "b.png".into();
            prop_assert_ne!(&key, &job.cache_path(root, version));
        }
    }

    #[test]
    fn shared_thumbnail_reads_qt_jpeg_and_rejects_oversized_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("图 %1.jpg");
        let mut source = fs::File::create(&path).unwrap();
        io::Write::write_all(&mut source, b"test").unwrap();
        source
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
            .unwrap();
        drop(source);
        let seed = format!(
            "thumb-v7|128|96|4|1700000000|0|{}",
            path.to_string_lossy().replace('\\', "/")
        );
        let key = hex::encode(Sha256::digest(seed));
        let cache = dir.path().join(format!("{key}.thumb"));
        fs::write(
            &cache,
            include_bytes!("../../../tools/release/fixtures/color.jpg"),
        )
        .unwrap();
        let mut request = Request {
            path,
            width: 128,
            height: 96,
            generation: 0,
        };
        let disk = DiskCache {
            dir: Some(dir.path().to_owned()),
            ..Default::default()
        };
        let image = disk.load(&request, &Arc::default()).unwrap().pixels;
        assert_eq!(image.dimensions(), (128, 96));
        request.width = 64;
        assert!(request.read_cached(&cache).is_none());
    }

    #[test]
    fn corrupt_cache_is_replaced_and_clear_preserves_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image.png");
        fs::write(
            &path,
            include_bytes!("../../../tools/release/fixtures/color.png"),
        )
        .unwrap();
        let request = Request {
            path,
            generation: 0,
            width: 64,
            height: 48,
        };
        let disk = DiskCache {
            dir: Some(dir.path().to_owned()),
            ..Default::default()
        };
        let cached =
            request.cache_path(dir.path(), media::FileVersion::read(&request.path).unwrap());
        fs::write(&cached, b"invalid").unwrap();
        let unrelated = dir.path().join("other.thumb");
        fs::write(&unrelated, b"leave alone").unwrap();
        let queue = Mutex::new(Queue::default());
        queue.lock().unwrap().replace(vec![request.clone()]);
        disk.process_pending(&queue, u64::MAX);
        let mut ready = queue.into_inner().unwrap().ready;
        let (_, Some(decoded)) = ready.pop().unwrap() else {
            panic!()
        };
        let decoded = decoded.pixels;
        assert_eq!(decoded.dimensions(), (64, 48));
        assert_eq!(request.read_cached(&cached).unwrap(), *decoded);
        image::RgbaImage::from_pixel(64, 48, image::Rgba([255, 0, 0, 255]))
            .save(&request.path)
            .unwrap();
        let replacement = disk.load(&request, &Arc::default()).unwrap().pixels;
        assert_eq!(replacement.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_ne!(replacement, decoded);
        disk.prune(true);
        assert!(!cached.exists());
        assert!(request.path.exists());
        assert!(unrelated.exists());
    }
}
