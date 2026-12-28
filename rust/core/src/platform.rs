use crate::{catalog::Sort, view::PreviewSettings};
use directories::ProjectDirs;

use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(all(target_os = "linux", feature = "x11"))]
pub mod x11;

// winit 0.30 在 X11 上可能把同一滚轮按键的按下和释放都报告成整格滚动。
#[derive(Default)]
pub struct X11Wheel {
    last: Option<([f32; 2], f32, std::time::Instant)>,
}

impl X11Wheel {
    pub fn duplicate(&mut self, point: [f32; 2], lines: f32, now: std::time::Instant) -> bool {
        let previous = self.last.take();
        if lines.abs() != 1. {
            return false;
        }
        if previous.is_some_and(|(p, delta, at)| {
            p == point
                && delta == lines
                && now.duration_since(at) < std::time::Duration::from_millis(100)
        }) {
            return true;
        }
        self.last = Some((point, lines, now));
        false
    }
}

fn dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("io.github", "gyl30", "imageviewer-rs")
}

pub fn cache_dir() -> Option<PathBuf> {
    Some(dirs()?.cache_dir().join("thumbnails"))
}

#[derive(Clone, Copy, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Geometry {
    pub size: Option<[f32; 2]>,
    pub position: Option<[f32; 2]>,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl Geometry {
    fn valid_size([w, h]: [f32; 2]) -> bool {
        (420.0..=32768.0).contains(&w) && (260.0..=32768.0).contains(&h)
    }

    pub fn record(&mut self, size: [f32; 2], position: Option<[f32; 2]>, maximized: bool) {
        self.maximized = maximized;
        if !maximized && Self::valid_size(size) {
            self.size = Some(size);
            if position.is_some() {
                self.position = position;
            }
        }
    }

    fn validate(&mut self) {
        self.size = self.size.filter(|&size| Self::valid_size(size));
        self.position = self
            .position
            .filter(|p| p.iter().all(|n| n.abs() <= 65536.));
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: Option<bool>,
    pub last_dir: PathBuf,
    pub folders: Vec<PathBuf>,
    pub images: Vec<PathBuf>,
    pub sort: Sort,
    pub preview: PreviewSettings,
    pub gallery_window: Geometry,
    pub preview_window: Geometry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecentGroup {
    Folders,
    Images,
}

impl Settings {
    fn path() -> Option<PathBuf> {
        Some(dirs()?.config_dir().join("settings.json"))
    }

    pub fn load() -> Self {
        let mut settings: Self = Self::path()
            .and_then(|p| fs::read(p).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        settings.dark.get_or_insert_with(crate::theme::system_dark);
        settings.gallery_window.validate();
        settings.preview_window.validate();
        settings.prune();
        settings
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(file.as_file_mut(), self)?;
        file.persist(path)?;
        Ok(())
    }

    pub fn prune(&mut self) {
        self.folders.retain(|path| path.is_dir());
        self.images.retain(|path| path.is_file());
    }

    pub fn remember(&mut self, path: &Path, folder: bool) {
        let list = if folder {
            &mut self.folders
        } else {
            &mut self.images
        };
        self.last_dir = if folder {
            path
        } else {
            path.parent().unwrap_or(path)
        }
        .into();
        list.retain(|entry| entry != path);
        list.insert(0, path.into());
        list.truncate(10);
    }

    pub fn rescan_folder(&mut self, root: &Path) -> Result<(), &'static str> {
        if !root.is_dir() {
            return Err("路径不存在，请检查后重试");
        }
        self.last_dir = root.to_owned();
        Ok(())
    }

    pub fn recent_groups(&self) -> impl Iterator<Item = (&'static str, RecentGroup)> {
        [
            ("最近文件夹", RecentGroup::Folders),
            ("最近图片", RecentGroup::Images),
        ]
        .into_iter()
        .filter(|&(_, group)| self.available_recent(Some(group)).next().is_some())
    }

    pub fn available_recent(&self, group: Option<RecentGroup>) -> impl Iterator<Item = &PathBuf> {
        self.folders
            .iter()
            .filter(move |path| group != Some(RecentGroup::Images) && path.is_dir())
            .chain(
                self.images
                    .iter()
                    .filter(move |path| group != Some(RecentGroup::Folders) && path.is_file()),
            )
    }

    pub fn recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.folders.iter().chain(&self.images)
    }
}

pub fn accepts_drop(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() || m.is_dir())
}

pub fn trash(path: &Path) -> io::Result<()> {
    if !path.is_file() {
        return Err(io::Error::other("图片不存在或已移动"));
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let result = Command::new("gio")
        .args(["trash", "--"])
        .arg(path)
        .output()?;
    #[cfg(target_os = "macos")]
    let result = Command::new("osascript")
        .args([
            "-e",
            r#"on run argv
        tell application "Finder" to delete POSIX file (item 1 of argv)
    end run"#,
        ])
        .arg(path)
        .output()?;
    #[cfg(windows)]
    let result = Command::new("powershell.exe")
        .env("IMAGEVIEWER_ITEM", path)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"$ErrorActionPreference='Stop'
            Add-Type -AssemblyName Microsoft.VisualBasic
            [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile(
                $env:IMAGEVIEWER_ITEM, 'OnlyErrorDialogs', 'SendToRecycleBin', 'ThrowException'
            )"#,
        ])
        .output()?;
    if result.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            String::from_utf8_lossy(&result.stderr).into_owned(),
        ))
    }
}

pub fn reveal(path: PathBuf) {
    if !path.exists() {
        return;
    }
    std::thread::spawn(move || {
        #[cfg(windows)]
        let _ = Command::new("explorer.exe")
            .arg("/select,")
            .arg(path)
            .status();
        #[cfg(target_os = "macos")]
        let _ = Command::new("open").arg("-R").arg(path).status();
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            if let Ok(url) = url::Url::from_file_path(&path)
                && Command::new("dbus-send")
                    .args([
                        "--session",
                        "--print-reply",
                        "--reply-timeout=2000",
                        "--dest=org.freedesktop.FileManager1",
                        "/org/freedesktop/FileManager1",
                        "org.freedesktop.FileManager1.ShowItems",
                    ])
                    .arg(format!("array:string:{}", url.as_str().replace(',', "%2C")))
                    .arg("string:")
                    .output()
                    .is_ok_and(|r| r.status.success())
            {
                return;
            }
            if let Some(dir) = path.parent() {
                let _ = Command::new("xdg-open").arg(dir).status();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn drops_accept_only_regular_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.png");
        assert!(accepts_drop(dir.path()));
        assert!(!accepts_drop(&file));
        fs::write(&file, []).unwrap();
        assert!(accepts_drop(&file));
        #[cfg(unix)]
        assert!(!accepts_drop(Path::new("/dev/null")));
    }

    #[test]
    fn x11_zoom_counts_pairs_but_keeps_motion_and_fractional_steps() {
        let mut wheel = X11Wheel::default();
        let time = std::time::Instant::now();
        let point = [10., 30.];
        let keep = (0..4).filter(|_| !wheel.duplicate(point, 1., time)).count();
        assert_eq!(keep, 2);
        for lines in [0.25, 0.25, 1., -1.] {
            assert!(!wheel.duplicate(point, lines, time));
        }
        assert!(!wheel.duplicate([11., 30.], -1., time));
        let later = time + std::time::Duration::from_millis(80);
        assert!(wheel.duplicate([11., 30.], -1., later));
        assert!(!wheel.duplicate(point, 1., later));
        assert!(!wheel.duplicate(point, 1., later + std::time::Duration::from_millis(101)));
    }

    #[test]
    fn restoring_a_maximized_window_preserves_its_normal_bounds() {
        let mut geometry = Geometry::default();
        geometry.record([720., 480.], Some([-800., 70.]), false);
        geometry.record([1920., 1080.], Some([0., 0.]), true);
        let mut restored: Geometry =
            serde_json::from_str(&serde_json::to_string(&geometry).unwrap()).unwrap();
        restored.validate();
        assert!(restored.maximized);
        assert_eq!(restored.size, Some([720., 480.]));
        restored.record([620., 260.], None, false);
        assert_eq!(restored.size, Some([620., 260.]));
        assert_eq!(restored.position, Some([-800., 70.]));
        assert!(!restored.maximized);
    }

    proptest! {
        #[test]
        fn recent_lists_are_separate_bounded_and_most_recent_first(
            history in prop::collection::vec((0u8..20, any::<bool>()), 0..80)
        ) {
            let mut settings = Settings::default();
            for &(id, folder) in &history {
                let path = PathBuf::from(format!("folder-{id}"));
                settings.remember(&path, folder);
            }
            let mut expected = Vec::new();
            for kind in [true, false] {
                let mut seen = std::collections::HashSet::new();
                expected.extend(history.iter().rev().filter(|&&(id, folder)| folder == kind && seen.insert(id))
                    .take(10).map(|(id, _)| PathBuf::from(format!("folder-{id}"))));
            }
            prop_assert!(settings.recent().eq(&expected));
        }
    }
}
