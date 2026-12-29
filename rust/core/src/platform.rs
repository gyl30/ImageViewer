use crate::theme::Theme;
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

#[cfg(target_os = "linux")]
pub fn restart_command() -> Command {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new("/proc/self/exe");
    let mut args = std::env::args_os();
    if let Some(name) = args.next() {
        command.arg0(name);
    }
    command.args(args);
    command
}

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
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "classic_theme"
    )]
    pub classic_theme: Option<Theme>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "classic_theme"
    )]
    pub previous_classic_theme: Option<Theme>,
    pub last_system_dark: Option<bool>,
    pub last_dir: PathBuf,
    pub folders: Vec<PathBuf>,
    pub images: Vec<PathBuf>,
    pub sort: Sort,
    pub preview: PreviewSettings,
    pub gallery_window: Geometry,
    pub preview_window: Geometry,
}

fn classic_theme<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Theme>, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(Theme::deserialize(value).ok().filter(|t| t.is_classic()))
}

const RECENT_LIMIT: usize = 10;

impl Settings {
    pub fn theme(&self) -> Theme {
        self.classic_theme
            .unwrap_or(if self.dark.unwrap_or_default() {
                Theme::Dark
            } else {
                // 另一前端可能已经把共享的明暗偏好切回亮色。
                self.previous_classic_theme.unwrap_or(Theme::Light)
            })
    }

    pub fn set_theme(&mut self, theme: Theme) {
        // 深色被重复应用（包括重启）时，不能用深色覆盖上次的亮色主题。
        if !theme.is_dark() {
            self.previous_classic_theme = None;
        } else if !self.theme().is_dark() {
            self.previous_classic_theme = self.classic_theme.or(self.previous_classic_theme);
        }
        self.classic_theme = theme.is_classic().then_some(theme);
        if !theme.is_classic() {
            self.dark = Some(theme.is_dark());
        }
    }

    pub fn system_theme_changed(&mut self, dark: bool) {
        // 桌面重复通知、重启都应保留用户在当前时段手动选定的主题。
        let previous = self.last_system_dark.replace(dark);
        if previous == Some(dark) {
            return;
        }
        if dark {
            self.set_theme(Theme::Dark);
        } else if previous.is_some() || self.previous_classic_theme.is_some() {
            let restore = self.classic_theme.or(self.previous_classic_theme);
            self.dark = Some(false);
            self.set_theme(restore.unwrap_or(Theme::Light));
        }
    }

    fn path() -> Option<PathBuf> {
        Some(dirs()?.config_dir().join("settings.json"))
    }

    pub fn load() -> Self {
        let mut settings: Self = Self::path()
            .and_then(|p| fs::read(p).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        if let Some(dark) = crate::theme::system_dark() {
            settings.system_theme_changed(dark);
        }
        settings.dark.get_or_insert(false);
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
        fn clean(paths: &mut Vec<PathBuf>, valid: fn(&Path) -> bool) {
            let mut recent = Vec::new();
            for path in paths.drain(..) {
                if !recent.contains(&path) && valid(&path) {
                    recent.push(path);
                    if recent.len() == RECENT_LIMIT {
                        break;
                    }
                }
            }
            *paths = recent;
        }
        clean(&mut self.folders, Path::is_dir);
        clean(&mut self.images, Path::is_file);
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
        list.truncate(RECENT_LIMIT);
    }

    pub fn rescan_folder(&mut self, root: &Path) -> Result<(), &'static str> {
        if !root.is_dir() {
            return Err("路径不存在，请检查后重试");
        }
        self.last_dir = root.to_owned();
        Ok(())
    }

    pub fn available_recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.folders
            .iter()
            .filter(|p| p.is_dir())
            .chain(self.images.iter().filter(|p| p.is_file()))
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
    #[cfg(target_os = "macos")]
    let result = {
        use trash2::macos::{DeleteMethod, TrashContextExtMacos};
        let mut context = trash2::TrashContext::new();
        context.set_delete_method(DeleteMethod::NsFileManager);
        context.delete(path)
    };
    #[cfg(not(target_os = "macos"))]
    let result = trash2::delete(path);
    result.map_err(io::Error::other)
}

pub fn reveal(path: PathBuf) {
    let Ok(path) = std::path::absolute(path) else {
        return;
    };
    let Ok(metadata) = path.metadata() else {
        return;
    };
    std::thread::spawn(move || {
        #[cfg(windows)]
        if Command::new("explorer.exe")
            .arg("/select,")
            .arg(&path)
            .status()
            .is_ok()
        {
            return;
        }
        #[cfg(target_os = "macos")]
        if metadata.is_file()
            && Command::new("open")
                .arg("-R")
                .arg(&path)
                .status()
                .is_ok_and(|r| r.success())
        {
            return;
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        if metadata.is_file()
            && let Ok(url) = url::Url::from_file_path(&path)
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
        #[cfg(windows)]
        let open = "explorer.exe";
        #[cfg(target_os = "macos")]
        let open = "open";
        #[cfg(not(any(target_os = "macos", windows)))]
        let open = "xdg-open";
        let dir = if metadata.is_dir() {
            &path
        } else {
            path.parent().unwrap_or(&path)
        };
        let _ = Command::new(open).arg(dir).status();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn trash_is_recoverable_and_failure_keeps_the_file() {
        if std::env::var_os("IMAGEVIEWER_TRASH_TEST").is_none() {
            let dir = tempfile::tempdir().unwrap();
            let result = Command::new(std::env::current_exe().unwrap())
                .arg("trash_is_recoverable_and_failure_keeps_the_file")
                .env("IMAGEVIEWER_TRASH_TEST", "1")
                .env("HOME", dir.path())
                .env("XDG_DATA_HOME", dir.path().join("data"))
                .env("PATH", "")
                .status()
                .unwrap();
            assert!(result.success());
            let bin = dir.path().join("data/Trash");
            assert_eq!(
                fs::read(bin.join("files/含 空格,逗号.png")).unwrap(),
                b"original"
            );
            assert!(bin.join("info/含 空格,逗号.png.trashinfo").is_file());
            return;
        }

        let root = PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap());
        let dir = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
        let path = dir.path().join("含 空格,逗号.png");
        fs::write(&path, b"original").unwrap();
        fs::create_dir(&root).unwrap();
        let bin = root.join("Trash");
        fs::write(&bin, []).unwrap();
        assert!(trash(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        fs::remove_file(&bin).unwrap();
        trash(&path).unwrap();
        assert!(!path.exists());
    }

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
    fn imported_history_preserves_only_the_first_ten_distinct_live_targets_per_kind() {
        let root = tempfile::tempdir().unwrap();
        for i in 0..12 {
            fs::create_dir(root.path().join(format!("dir{i}"))).unwrap();
            fs::write(root.path().join(format!("file{i}")), []).unwrap();
        }
        proptest!(|(ids in prop::collection::vec(0usize..15, 0..45))| {
            let paths = |kind: &str| ids.iter().map(|i| root.path().join(format!("{kind}{i}"))).collect();
            let mut settings = Settings { folders: paths("dir"), images: paths("file"), ..Default::default() };
            settings.folders.insert(0, root.path().join("file0"));
            settings.images.insert(0, root.path().join("dir0"));
            let mut live = Vec::new();
            for &id in &ids {
                if id < 12 && !live.contains(&id) { live.push(id); }
            }
            let expected: Vec<_> = ["dir", "file"].into_iter().flat_map(|kind|
                live.iter().take(10).map(move |id| format!("{kind}{id}"))).collect();
            for _ in 0..2 {
                settings.prune();
                prop_assert!(settings.recent().map(|p| p.file_name().unwrap().to_string_lossy()).eq(expected.iter().map(String::as_str)));
            }
        });
    }

    proptest! {
        #[test]
        fn restoring_a_maximized_window_preserves_its_normal_bounds(
            w in 420u16..=32768, h in 260u16..=32768, x in -65536i32..=65536, y in -65536i32..=65536,
            widths in prop::collection::vec(0u16..=65535, 1..15),
        ) {
            let mut geometry = Geometry::default();
            let size = [w.into(), h.into()];
            let pos = Some([x as f32, y as f32]);
            geometry.record(size, pos, false);
            for width in widths { geometry.record([width.into(), 1080.], Some([0., 0.]), true); }
            let mut restored: Geometry = serde_json::from_slice(&serde_json::to_vec(&geometry).unwrap()).unwrap();
            restored.validate();
            prop_assert!(restored.maximized);
            prop_assert_eq!(restored.size, Some(size));
            restored.record([620., 260.], None, false);
            prop_assert_eq!(restored.size, Some([620., 260.]));
            prop_assert_eq!(restored.position, pos);
            prop_assert!(!restored.maximized);
        }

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
