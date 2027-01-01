use crate::catalog::{Catalog, Photo};
use std::path::{Path, PathBuf};

pub enum Source {
    Gallery,
    Snapshot(Vec<Photo>),
    Single(PathBuf),
}

pub enum Removal {
    Keep,
    Close,
    Navigate(usize),
}

impl Source {
    pub fn path<'a>(&'a self, catalog: &'a Catalog, index: usize) -> &'a Path {
        match self {
            Self::Gallery => &catalog.photos()[index].path,
            Self::Snapshot(photos) => &photos[index].path,
            Self::Single(path) => path,
        }
    }

    /// 打开首尾图时只有一个邻居。连续翻页沿原方向预读，跳转时不猜方向。
    pub fn adjacent<'a>(
        &'a self,
        catalog: &'a Catalog,
        previous: Option<usize>,
        index: usize,
    ) -> Option<&'a Path> {
        let count = self.count(catalog);
        let next = match previous {
            None if index == 0 => 1,
            None if index + 1 == count => index.checked_sub(1)?,
            Some(from) if from + 1 == index => index + 1,
            Some(from) if index + 1 == from => index.checked_sub(1)?,
            _ => return None,
        };
        (next < count).then(|| self.path(catalog, next))
    }

    pub fn gallery_index(&self, catalog: &Catalog, index: usize) -> Option<usize> {
        match self {
            Self::Gallery => (index < catalog.photos().len()).then_some(index),
            Self::Snapshot(photos) => catalog.index(&photos.get(index)?.path),
            Self::Single(_) => None,
        }
    }

    pub fn count(&self, catalog: &Catalog) -> usize {
        match self {
            Self::Gallery => catalog.photos().len(),
            Self::Snapshot(photos) => photos.len(),
            Self::Single(_) => 1,
        }
    }

    /// 切换目录时接管已扫描的列表。旧扫描随 catalog 释放，不再追加图片。
    pub fn detach(&mut self, catalog: Catalog) {
        if matches!(self, Self::Gallery) {
            *self = Self::Snapshot(catalog.into_photos());
        }
    }

    /// 图库已经删除过目标。预览可能来自旧目录，须独立按路径匹配。
    pub fn removed(
        &mut self,
        catalog: &Catalog,
        removed: Option<usize>,
        path: &Path,
        current: &mut usize,
    ) -> Removal {
        let index = match self {
            Self::Gallery => removed,
            Self::Snapshot(photos) => photos.iter().position(|p| p.path == path).inspect(|&i| {
                photos.remove(i);
            }),
            Self::Single(file) => {
                return if file == path {
                    Removal::Close
                } else {
                    Removal::Keep
                };
            }
        };
        let Some(i) = index else { return Removal::Keep };
        if i == *current {
            return self
                .count(catalog)
                .checked_sub(1)
                .map_or(Removal::Close, |last| Removal::Navigate(i.min(last)));
        }
        *current -= usize::from(i < *current);
        Removal::Keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;

    fn photo(i: usize) -> Photo {
        Photo {
            path: format!("/photos/2026/batch-{}/{i:06}.jpg", i / 1000).into(),
            width: 1024,
            height: 768,
            bytes: 12345,
        }
    }

    proptest! {
        #[test]
        fn snapshot_selection_matches_first_surviving_path(
            ids in prop::collection::vec(0usize..24, 0..64),
            actions in prop::collection::vec((0usize..24, 0u8..3), 1..48),
        ) {
            let source = Source::Snapshot((0..24).map(photo).collect());
            let mut catalog = Catalog::default();
            catalog.extend(ids.iter().copied().map(photo));
            let mut expected = ids;
            for (id, op) in actions {
                let index = expected.iter().position(|&v| v == id);
                prop_assert_eq!(source.gallery_index(&catalog, id), index);
                if op == 1 {
                    catalog.extend([photo(id)]);
                    expected.push(id);
                } else if op == 2 {
                    prop_assert_eq!(catalog.remove(&photo(id).path), index);
                    if let Some(i) = index {
                        expected.remove(i);
                    }
                }
                prop_assert_eq!(source.gallery_index(&catalog, id),
                    expected.iter().position(|&v| v == id));
            }
        }

        #[test]
        fn preview_tracks_append_detach_and_delete(
            count in 1usize..48,
            start in any::<prop::sample::Index>(),
            detach in any::<bool>(),
            actions in prop::collection::vec(0usize..50, 1..64),
        ) {
            let mut catalog = Catalog::default();
            let mut source = Source::Gallery;
            let mut expected = Vec::new();
            for i in 0..count {
                catalog.extend([photo(i)]);
                expected.push(photo(i).path);
                prop_assert_eq!(source.count(&catalog), i + 1);
            }
            if detach {
                source.detach(std::mem::take(&mut catalog));
                catalog.extend((0..count).rev().map(photo));
            }
            let mut current = start.index(count);
            for n in actions {
                let path = photo(n).path;
                let previous = expected[current].clone();
                let removed = catalog.remove(&path);
                let action = source.removed(&catalog, removed, &path, &mut current);
                let old = expected.iter().position(|p| *p == previous).unwrap();
                expected.retain(|p| p != &path);
                if expected.is_empty() {
                    prop_assert!(matches!(action, Removal::Close));
                    break;
                }
                match action {
                    Removal::Keep => prop_assert_ne!(&previous, &path),
                    Removal::Close => return Err(TestCaseError::fail("提前关闭预览")),
                    Removal::Navigate(i) => {
                        prop_assert_eq!(&previous, &path);
                        current = i;
                    }
                }
                let wanted = expected.iter().position(|p| *p == previous)
                    .unwrap_or_else(|| old.min(expected.len() - 1));
                prop_assert_eq!(current, wanted);
                prop_assert_eq!(source.count(&catalog), expected.len());
                prop_assert_eq!(source.path(&catalog, current), &expected[wanted]);
            }
        }
    }

    #[test]
    fn prefetch_uses_the_only_neighbor_on_open_then_follows_single_steps() {
        let mut catalog = Catalog::default();
        catalog.extend((0..5).map(photo));
        let mut source = Source::Gallery;
        for _ in 0..2 {
            assert_eq!(
                source.adjacent(&catalog, None, 0),
                Some(photo(1).path.as_path())
            );
            assert_eq!(
                source.adjacent(&catalog, None, 4),
                Some(photo(3).path.as_path())
            );
            assert!(source.adjacent(&catalog, None, 2).is_none());
            assert_eq!(
                source.adjacent(&catalog, Some(1), 2),
                Some(photo(3).path.as_path())
            );
            assert_eq!(
                source.adjacent(&catalog, Some(3), 2),
                Some(photo(1).path.as_path())
            );
            for (from, to) in [(1, 0), (3, 4), (2, 2), (0, 3)] {
                assert!(source.adjacent(&catalog, Some(from), to).is_none());
            }
            source.detach(std::mem::take(&mut catalog));
        }
    }

    #[test]
    fn single_image_ignores_gallery_changes() {
        let mut source = Source::Single("outside.jpg".into());
        let catalog = Catalog::default();
        assert!(source.adjacent(&catalog, None, 0).is_none());
        source.detach(Catalog::default());
        let mut i = 0;
        assert!(matches!(
            source.removed(&catalog, Some(0), Path::new("other.jpg"), &mut i),
            Removal::Keep
        ));
        assert_eq!(source.path(&catalog, i), Path::new("outside.jpg"));
        assert!(matches!(
            source.removed(&catalog, None, Path::new("outside.jpg"), &mut i),
            Removal::Close
        ));
    }

    #[test]
    #[ignore = "仅手动运行图库切换基准"]
    fn switch_gallery() {
        use std::{hint::black_box, time::Instant};
        let mut samples = vec![];
        for _ in 0..21 {
            let mut catalog = Catalog::default();
            catalog.extend((0..100_000).map(photo));
            let mut source = Source::Gallery;
            let start = Instant::now();
            source.detach(black_box(catalog));
            let empty = Catalog::default();
            assert_eq!(source.count(&empty), 100_000);
            let mut bytes = 0;
            for index in (0..100_000).step_by(100) {
                bytes += black_box(source.path(&empty, index)).as_os_str().len();
            }
            black_box(&source);
            samples.push(start.elapsed());
            assert!(bytes > 0);
        }
        samples.sort();
        println!(
            "100000 张，切换图库并读取 1000 个路径的中位耗时 {:?}",
            samples[10]
        );
    }

    #[test]
    #[ignore = "仅手动运行图库重新排序后的预览定位基准"]
    fn snapshot_lookup() {
        use std::{hint::black_box, time::Instant};
        let n = 100_000;
        let source = Source::Snapshot((0..n).map(photo).collect());
        let mut gallery = Catalog::default();
        gallery.extend((0..n).rev().map(photo));
        let start = Instant::now();
        for i in 0..512 {
            let pos = n / 2 + i;
            let path = source.path(&gallery, pos);
            let actual = gallery.index(black_box(path));
            assert_eq!(actual, Some(n - 1 - pos));
        }
        println!("512 次重排后定位，含首次查询 {:?}", start.elapsed());
    }
}
