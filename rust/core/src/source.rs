use crate::catalog::Catalog;
use std::path::{Path, PathBuf};
pub enum Source {
    Gallery,
    Snapshot(Vec<PathBuf>),
}

impl Source {
    pub fn path<'a>(&'a self, catalog: &'a Catalog, index: usize) -> &'a Path {
        match self {
            Self::Gallery => &catalog.photos[index].path,
            Self::Snapshot(paths) => &paths[index],
        }
    }

    pub fn count(&self, catalog: &Catalog) -> usize {
        match self {
            Self::Gallery => catalog.photos.len(),
            Self::Snapshot(paths) => paths.len(),
        }
    }

    pub fn detach(&mut self, catalog: &Catalog) {
        if matches!(self, Self::Gallery) {
            *self = Self::Snapshot(catalog.photos.iter().map(|p| p.path.clone()).collect());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Photo;

    #[test]
    fn preview_follows_the_scan_until_the_gallery_changes() {
        let mut catalog = Catalog::default();
        let mut active = Source::Gallery;
        let single = Source::Snapshot(vec!["outside.jpg".into()]);
        for path in ["a.jpg", "b.jpg"] {
            catalog.photos.push(Photo {
                path: path.into(),
                width: 1,
                height: 1,
                bytes: 1,
            });
        }
        assert_eq!(active.count(&catalog), 2);
        assert_eq!(single.count(&catalog), 1);
        active.detach(&catalog);
        catalog.photos.reverse();
        assert_eq!(active.path(&catalog, 0), Path::new("a.jpg"));
        catalog.photos.clear();
        assert_eq!(active.path(&catalog, 1), Path::new("b.jpg"));
        assert_eq!(single.path(&catalog, 0), Path::new("outside.jpg"));
    }
}
