use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::SystemTime,
};

use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use lru::LruCache;
use sha2::{Digest, Sha256};
use std::sync::Arc;

use crate::{catalog::Photo, media};

const MEMORY_LIMIT: usize = 64 << 20;
const DISK_LIMIT: u64 = 128 << 20;
const FILE_LIMIT: usize = 1000;
const IN_FLIGHT: usize = 4;

struct Request {
    generation: u64,
    path: PathBuf,
    width: u32,
    height: u32,
}

impl Request {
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
    bytes: u64,
    files: usize,
}

impl DiskCache {
    fn prune(&mut self, clear: bool) {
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
        self.bytes = files.iter().map(|f| f.1).sum();
        self.files = files.len();
        if !clear && self.bytes <= DISK_LIMIT && self.files <= FILE_LIMIT {
            return;
        }
        files.sort_unstable_by_key(|f| f.0);
        for (_, bytes, path) in files {
            if !clear && self.bytes <= DISK_LIMIT * 4 / 5 && self.files <= FILE_LIMIT * 4 / 5 {
                break;
            }
            if fs::remove_file(path).is_ok() {
                self.files -= 1;
                self.bytes -= bytes;
            }
        }
    }

    fn load(&mut self, request: &Request) -> Option<RgbaImage> {
        for _ in 0..2 {
            let version = media::FileVersion::read(&request.path)?;
            let cache = self
                .dir
                .as_ref()
                .map(|dir| request.cache_path(dir, version));
            let cached = cache.as_ref().and_then(|p| request.read_cached(p));
            let hit = cached.is_some();
            let image =
                cached.or_else(|| media::thumbnail(&request.path, request.width, request.height));
            if media::FileVersion::read(&request.path)? != version {
                continue;
            }
            if !hit && let (Some(path), Some(pixels)) = (cache, &image) {
                let _ = self.write(&path, pixels);
            }
            return image;
        }
        None
    }

    fn write(&mut self, path: &Path, image: &RgbaImage) -> io::Result<()> {
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        image
            .write_to(&mut tmp, ImageFormat::Png)
            .map_err(io::Error::other)?;
        let previous = fs::metadata(path).ok();
        let file = tmp.persist(path)?;
        self.bytes = self
            .bytes
            .saturating_sub(previous.as_ref().map_or(0, fs::Metadata::len))
            + file.metadata()?.len();
        self.files += usize::from(previous.is_none());
        if self.bytes > DISK_LIMIT || self.files > FILE_LIMIT {
            self.prune(false);
        }
        Ok(())
    }
}

pub struct Tile<T> {
    requested: u32,
    pub texture: Option<T>,
    bytes: usize,
}

enum Job {
    Load(Request, Arc<dyn Fn() + Send + Sync>),
    Clear,
}

pub struct Thumbnails<T> {
    generation: u64,
    jobs: SyncSender<Job>,
    results: Receiver<(Request, Option<RgbaImage>)>,
    pending: HashSet<PathBuf>,
    cache: LruCache<PathBuf, Tile<T>>,
    bytes: usize,
    clearing: bool,
    visible_count: usize,
}

impl<T> Thumbnails<T> {
    pub fn new(dir: Option<PathBuf>) -> io::Result<Self> {
        let (jobs, rx) = mpsc::sync_channel(IN_FLIGHT + 1);
        let (tx, results) = mpsc::sync_channel(IN_FLIGHT);
        thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || {
                let mut disk = DiskCache {
                    dir,
                    ..Default::default()
                };
                disk.prune(false);
                for job in rx {
                    match job {
                        Job::Clear => disk.prune(true),
                        Job::Load(request, wake) => {
                            let image = disk.load(&request);
                            if tx.send((request, image)).is_err() {
                                break;
                            }
                            wake();
                        }
                    }
                }
            })?;
        Ok(Self {
            generation: 0,
            jobs,
            results,
            pending: HashSet::new(),
            cache: LruCache::unbounded(),
            bytes: 0,
            clearing: false,
            visible_count: 0,
        })
    }

    pub fn reset(&mut self) {
        self.generation += 1;
        self.bytes = 0;
        self.cache.clear();
    }

    pub fn clear(&mut self) {
        self.trim(true);
        self.clearing = true;
        self.try_clear();
    }

    fn try_clear(&mut self) {
        if self.clearing && self.jobs.try_send(Job::Clear).is_ok() {
            self.clearing = false;
        }
    }

    pub fn busy(&self) -> bool {
        !self.pending.is_empty() || self.clearing
    }
    pub fn receive(&mut self, mut upload: impl FnMut(RgbaImage) -> T) -> bool {
        let mut changed = false;
        while let Ok((job, pixels)) = self.results.try_recv() {
            changed = true;
            self.pending.remove(&job.path);
            if job.generation != self.generation {
                continue;
            }
            let bytes = pixels.as_ref().map_or(0, |p| p.len());
            let texture = pixels.map(&mut upload);
            if texture.is_none()
                && let Some(old) = self.cache.get_mut(&job.path)
            {
                old.requested = job.width;
                continue;
            }
            let tile = Tile {
                requested: job.width,
                texture,
                bytes,
            };
            self.bytes += tile.bytes;
            if let Some(old) = self.cache.put(job.path, tile) {
                self.bytes -= old.bytes;
            }
        }

        changed
    }

    pub fn request(
        &mut self,
        photos: &[Photo],
        visible: &[usize],
        width: f32,
        side: u32,
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        let wake = Arc::new(wake);
        let target = width.round().max(1.0) as u32;
        self.try_clear();
        for &i in visible {
            let photo = &photos[i];
            let aspect = photo.height as f64 / photo.width as f64;
            let width = target
                .min(photo.width)
                .min(side)
                .min((side as f64 / aspect) as u32)
                .max(1);
            let height = ((u64::from(width) * u64::from(photo.height))
                .div_ceil(u64::from(photo.width.max(1))) as u32)
                .clamp(1, side);
            if let Some(tile) = self.cache.get(&photo.path)
                && width as f32 <= tile.requested as f32 * 1.1
            {
                continue;
            }
            if self.clearing
                || self.pending.len() >= IN_FLIGHT
                || self.pending.contains(&photo.path)
            {
                continue;
            }
            let request = Request {
                generation: self.generation,
                path: photo.path.clone(),
                width,
                height,
            };
            if self.jobs.try_send(Job::Load(request, wake.clone())).is_ok() {
                self.pending.insert(photo.path.clone());
            }
        }
        self.visible_count = visible.len();
        self.trim(false);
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

    pub fn tile(&self, photo: &Photo) -> Option<&Tile<T>> {
        self.cache.peek(&photo.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;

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
        let mut disk = DiskCache {
            dir: Some(dir.path().to_owned()),
            ..Default::default()
        };
        let image = disk.load(&request).unwrap();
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
        let mut disk = DiskCache {
            dir: Some(dir.path().to_owned()),
            ..Default::default()
        };
        let cached =
            request.cache_path(dir.path(), media::FileVersion::read(&request.path).unwrap());
        fs::write(&cached, b"invalid").unwrap();
        let unrelated = dir.path().join("other.thumb");
        fs::write(&unrelated, b"leave alone").unwrap();
        let decoded = disk.load(&request).unwrap();
        assert_eq!(decoded.dimensions(), (64, 48));
        assert_eq!(request.read_cached(&cached).unwrap(), decoded);
        image::RgbaImage::from_pixel(64, 48, image::Rgba([255, 0, 0, 255]))
            .save(&request.path)
            .unwrap();
        let replacement = disk.load(&request).unwrap();
        assert_eq!(replacement.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_ne!(replacement, decoded);
        disk.prune(true);
        assert!(!cached.exists());
        assert!(request.path.exists());
        assert!(unrelated.exists());
    }
}
