use crate::{catalog::Sort, view::PreviewSettings};
use directories::ProjectDirs;

use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

fn dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("io.github", "gyl30", "imageviewer-rs")
}

pub fn cache_dir() -> Option<PathBuf> {
    Some(dirs()?.cache_dir().join("thumbnails"))
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Geometry {
    pub size: Option<[f32; 2]>,
    pub position: Option<[f32; 2]>,
    pub maximized: bool,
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

impl Settings {
    fn path() -> Option<PathBuf> {
        Some(dirs()?.config_dir().join("settings.json"))
    }

    pub fn load() -> Self {
        let mut settings: Self = Self::path()
            .and_then(|p| fs::read(p).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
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

    pub fn recent(&self) -> impl Iterator<Item = &PathBuf> {
        self.folders.iter().chain(&self.images)
    }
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
