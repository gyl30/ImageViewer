use crate::{media, worker::Results};
use hashbrown::{DefaultHashBuilder, HashTable};
use icu_casemap::CaseMapper;
use icu_collator::{
    Collator, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, OnceCell},
    collections::HashSet,
    hash::BuildHasher,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::TryRecvError,
    },
    time::{Duration, Instant, SystemTime},
};
use walkdir::WalkDir;

pub const FORMATS: &[&str] = &["jpg", "jpeg", "png", "bmp", "gif", "webp"];

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Size,
}

#[derive(Default, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

pub struct Photo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

struct Entry {
    path: PathBuf,
    bytes: u64,
    sort_value: i128,
}

fn modified_millis(time: SystemTime) -> i128 {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i128,
        Err(e) => -(e.duration().as_millis() as i128),
    }
}

fn compare_paths(a: &Path, b: &Path) -> std::cmp::Ordering {
    let left = a.to_string_lossy();
    let right = b.to_string_lossy();
    let mapper = CaseMapper::new();
    let folded = |c: char| {
        let mut units = [0; 2];
        mapper.simple_fold(c).encode_utf16(&mut units);
        units
    };
    left.chars()
        .map(folded)
        .cmp(right.chars().map(folded))
        .then_with(|| left.encode_utf16().cmp(right.encode_utf16()))
        .then_with(|| a.cmp(b))
}

pub enum Batch {
    Prepared(usize),
    Images(Vec<Photo>),
    Failed,
    Finished(Duration),
}

pub fn scan(root: &Path, sort: Sort, stop: &AtomicBool, send: &mut dyn FnMut(Batch) -> bool) {
    let start = Instant::now();
    if !root.is_dir() || std::fs::read_dir(root).is_err() {
        send(Batch::Failed);
        return;
    }
    let mut files = Vec::new();
    let entries = WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().as_encoded_bytes().starts_with(b"."));
    for entry in entries {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| FORMATS.iter().any(|f| ext.eq_ignore_ascii_case(f)))
        {
            continue;
        }
        let Ok(info) = path.metadata() else { continue };
        if info.is_file() {
            files.push(Entry {
                path: entry.into_path(),
                bytes: info.len(),
                sort_value: match sort.key {
                    SortKey::Name => 0,
                    SortKey::Modified => info.modified().map_or(0, modified_millis),
                    SortKey::Size => info.len().into(),
                },
            });
        }
    }
    let mut prefs = sys_locale::get_locale()
        .and_then(|s| s.parse::<icu_locale_core::Locale>().ok())
        .map(CollatorPreferences::from)
        .unwrap_or_default();
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Secondary);
    let collator = Collator::try_new(prefs, options).expect("内置 ICU 排序数据");
    files.sort_unstable_by(|a, b| {
        let order = a
            .sort_value
            .cmp(&b.sort_value)
            .then_with(|| collator.compare(&name(&a.path), &name(&b.path)))
            .then_with(|| compare_paths(&a.path, &b.path));
        if sort.descending {
            order.reverse()
        } else {
            order
        }
    });
    if !send(Batch::Prepared(files.len())) {
        return;
    }
    // 每检查一批候选文件就交付可读图片，避免损坏文件拖延首屏。
    const BATCH_SIZE: usize = 500;
    let mut batch = Vec::new();
    let count = files.len();
    for (i, file) in files.into_iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if let Some((width, height)) = media::dimensions(&file.path) {
            batch.push(Photo {
                path: file.path,
                width,
                height,
                bytes: file.bytes,
            });
        }
        if ((i + 1).is_multiple_of(BATCH_SIZE) || i + 1 == count)
            && !batch.is_empty()
            && !send(Batch::Images(std::mem::take(&mut batch)))
        {
            return;
        }
    }
    send(Batch::Finished(start.elapsed()));
}

pub fn name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

#[derive(Default)]
pub enum State {
    #[default]
    Welcome,
    Scanning {
        stream: Results<Batch>,
        expected: usize,
        removed: HashSet<PathBuf>,
    },
    Ready(Duration),
    Failed,
}

#[derive(Default)]
pub struct Catalog {
    pub root: PathBuf,
    photos: Vec<Photo>,
    pub state: State,
    selected_size: Cell<Option<(usize, u64)>>,
    positions: OnceCell<(DefaultHashBuilder, HashTable<usize>)>,
}

impl Catalog {
    pub fn new(root: PathBuf, stream: Results<Batch>) -> Self {
        Self {
            root,
            state: State::Scanning {
                stream,
                expected: 0,
                removed: HashSet::new(),
            },
            ..Self::default()
        }
    }

    pub fn photos(&self) -> &[Photo] {
        &self.photos
    }

    pub fn selection_detail(&self, selected: Option<usize>) -> String {
        let Some(index) = selected.filter(|&i| i < self.photos.len()) else {
            self.selected_size.set(None);
            return String::new();
        };
        let photo = &self.photos[index];
        let bytes = match self.selected_size.get() {
            Some((i, bytes)) if i == index => bytes,
            _ => {
                let bytes = photo.path.metadata().map_or(0, |m| m.len());
                self.selected_size.set(Some((index, bytes)));
                bytes
            }
        };
        format!(
            "{} | {}x{} | {}",
            name(&photo.path),
            photo.width,
            photo.height,
            crate::file_size(bytes)
        )
    }

    pub(crate) fn into_photos(self) -> Vec<Photo> {
        self.photos
    }

    pub fn update(&mut self) -> bool {
        let mut changed = false;
        while let State::Scanning {
            stream,
            expected,
            removed,
        } = &mut self.state
        {
            match stream.messages.try_recv() {
                Ok(Batch::Prepared(count)) => *expected = count,
                Ok(Batch::Images(images)) => {
                    self.positions.take();
                    self.photos
                        .extend(images.into_iter().filter(|p| !removed.contains(&p.path)));
                }
                Ok(Batch::Finished(time)) => self.state = State::Ready(time),
                Ok(Batch::Failed) | Err(TryRecvError::Disconnected) => self.state = State::Failed,
                Err(TryRecvError::Empty) => break,
            }
            changed = true;
        }
        changed
    }

    pub fn index(&self, path: &Path) -> Option<usize> {
        // 扫描期间批次频繁追加，避免反复建表。索引只保存位置，不复制路径。
        if matches!(self.state, State::Scanning { .. }) {
            return self.photos.iter().position(|p| p.path == path);
        }
        let (hasher, table) = self.positions.get_or_init(|| {
            let hasher = DefaultHashBuilder::default();
            let mut table = HashTable::with_capacity(self.photos.len());
            let hash = |&i: &usize| hasher.hash_one(&self.photos[i].path);
            for i in 0..self.photos.len() {
                table
                    .entry(
                        hash(&i),
                        |&j| self.photos[i].path == self.photos[j].path,
                        hash,
                    )
                    .or_insert(i);
            }
            (hasher, table)
        });
        table
            .find(hasher.hash_one(path), |&i| self.photos[i].path == path)
            .copied()
    }

    pub fn remove(&mut self, path: &Path) -> Option<usize> {
        if let State::Scanning { removed, .. } = &mut self.state {
            removed.insert(path.into());
        }
        let index = self.photos.iter().position(|p| p.path == path)?;
        self.positions.take();
        self.selected_size.set(None);
        self.photos.remove(index);
        Some(index)
    }
}

#[cfg(test)]
impl Extend<Photo> for Catalog {
    fn extend<T: IntoIterator<Item = Photo>>(&mut self, iter: T) {
        self.positions.take();
        self.photos.extend(iter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn assert_order<const N: usize>(root: &Path, key: SortKey, paths: [&str; N]) {
        let mut expected = paths.map(|p| root.join(p));
        for descending in [false, true] {
            let mut found = Vec::new();
            scan(
                root,
                Sort { key, descending },
                &AtomicBool::new(false),
                &mut |batch| {
                    if let Batch::Images(photos) = batch {
                        found.extend(photos.into_iter().map(|p| p.path));
                    }
                    true
                },
            );
            assert_eq!(found, expected, "{key:?} descending={descending}");
            expected.reverse();
        }
    }

    #[test]
    fn equal_names_use_case_insensitive_directory_order() {
        let dir = tempfile::tempdir().unwrap();
        let paths = [
            "a/same.bmp",
            "Z/SAME.bmp",
            "β/same.bmp",
            "Ω/same.bmp",
            "\u{10000}/same.bmp",
            "\u{e000}/same.bmp",
        ];
        for path in paths {
            let file = dir.path().join(path);
            fs::create_dir(file.parent().unwrap()).unwrap();
            fs::copy("../../tools/release/fixtures/color.bmp", file).unwrap();
        }
        for key in [SortKey::Name, SortKey::Size] {
            assert_order(dir.path(), key, paths);
        }
    }

    #[test]
    fn modifications_in_the_same_millisecond_use_name_order() {
        let dir = tempfile::tempdir().unwrap();
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        for (file, time) in [
            ("a.bmp", base + Duration::from_micros(2000)),
            ("t.bmp", base + Duration::from_micros(700)),
            ("u.bmp", base + Duration::from_micros(200)),
        ] {
            let path = dir.path().join(file);
            fs::copy("../../tools/release/fixtures/color.bmp", &path).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        }
        assert_order(dir.path(), SortKey::Modified, ["t.bmp", "u.bmp", "a.bmp"]);
    }

    #[test]
    fn sort_modes_skip_hidden_and_corrupt_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("nested")).unwrap();
        fs::copy(
            "../../tools/release/fixtures/color.png",
            root.join(".hidden.png"),
        )
        .unwrap();
        fs::write(root.join("bad.png"), b"corrupt").unwrap();
        fs::copy(
            "../../tools/release/fixtures/color.png",
            root.join("A10.png"),
        )
        .unwrap();
        let large = root.join("nested/a2.BMP");
        fs::copy("../../tools/release/fixtures/color.bmp", &large).unwrap();
        let later = SystemTime::now() + Duration::from_secs(30);
        fs::File::options()
            .write(true)
            .open(large)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_order(root, SortKey::Name, ["nested/a2.BMP", "A10.png"]);
        for key in [SortKey::Modified, SortKey::Size] {
            assert_order(root, key, ["A10.png", "nested/a2.BMP"]);
        }
    }

    #[test]
    fn gallery_scan_displays_each_group_of_candidates_even_with_unreadable_files() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..501 {
            let path = dir.path().join(format!("{i:03}.bmp"));
            if matches!(i, 0 | 500) {
                fs::copy("../../tools/release/fixtures/color.bmp", path).unwrap();
            } else {
                fs::write(path, []).unwrap();
            }
        }
        let mut batches = Vec::new();
        let mut finished = false;
        scan(
            dir.path(),
            Sort::default(),
            &AtomicBool::new(false),
            &mut |batch| {
                match batch {
                    Batch::Prepared(n) => assert_eq!(n, 501),
                    Batch::Images(photos) => {
                        batches.push(
                            photos
                                .into_iter()
                                .map(|photo| photo.path)
                                .collect::<Vec<_>>(),
                        );
                        return batches.len() < 2;
                    }
                    Batch::Finished(_) => finished = true,
                    Batch::Failed => panic!("文件夹可读"),
                }
                true
            },
        );
        assert_eq!(
            batches,
            [[dir.path().join("000.bmp")], [dir.path().join("500.bmp")]]
        );
        assert!(!finished);
    }

    #[test]
    fn queued_batch_cannot_restore_a_trashed_photo() {
        let worker = crate::worker::Worker::new("test-scan").unwrap();
        let stream = worker.start(
            || {},
            |_, send| {
                let photos = ["removed", "visible"].map(|path| Photo {
                    path: path.into(),
                    width: 1,
                    height: 1,
                    bytes: 1,
                });
                send(Batch::Images(photos.into()));
                send(Batch::Finished(Duration::ZERO));
            },
        );
        let mut catalog = Catalog::new("gallery".into(), stream);
        assert_eq!(catalog.remove(Path::new("removed")), None);
        let deadline = Instant::now() + Duration::from_secs(3);
        while matches!(catalog.state, State::Scanning { .. }) {
            assert!(Instant::now() < deadline);
            catalog.update();
            std::thread::yield_now();
        }
        assert!(matches!(catalog.state, State::Ready(_)));
        assert_eq!(catalog.photos.len(), 1);
        assert_eq!(catalog.photos[0].path, Path::new("visible"));
    }
}
