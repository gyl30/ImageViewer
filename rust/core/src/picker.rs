//! 单选图片或目录。浏览目录只改变选择器，确认后才交给图库。
use crate::{
    catalog::name,
    media::FILE_EXTENSIONS,
    worker::{Results, Worker},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::TryRecvError,
    },
    time::{Duration, Instant},
};

const PAGE: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Parent,
    Home,
    Hidden,
    Previous,
    Next,
    Click(usize),
    Select(usize),
    Clear,
    Enter,
    Accept,
}

pub struct Item {
    pub label: String,
    pub action: Pick,
    pub selected: bool,
}

struct Entry {
    path: PathBuf,
    folder: bool,
}

pub struct Picker {
    worker: Worker,
    pending: Option<Results<io::Result<Vec<Entry>>>>,
    dir: PathBuf,
    entries: Vec<Entry>,
    selected: Option<usize>,
    click: Option<Instant>,
    hidden: bool,
    failed: bool,
}

fn home() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().to_owned())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn read(dir: &Path, hidden: bool, stop: &AtomicBool) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Ok(entry) = entry else { continue };
        if !hidden && entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let kind = if kind.is_symlink() {
            let Ok(metadata) = path.metadata() else {
                continue;
            };
            metadata.file_type()
        } else {
            kind
        };
        if kind.is_dir()
            || (kind.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| FILE_EXTENSIONS.iter().any(|f| ext.eq_ignore_ascii_case(f))))
        {
            entries.push(Entry {
                path,
                folder: kind.is_dir(),
            });
        }
    }
    entries.sort_unstable_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.path.cmp(&b.path)));
    Ok(entries)
}

impl Picker {
    pub fn new(last: &Path) -> io::Result<Self> {
        let mut picker = Self {
            worker: Worker::new("picker")?,
            pending: None,
            dir: if last.as_os_str().is_empty() {
                home()
            } else {
                last.into()
            },
            entries: Vec::new(),
            selected: None,
            click: None,
            hidden: false,
            failed: false,
        };
        picker.reload();
        Ok(picker)
    }

    fn reload(&mut self) {
        self.entries.clear();
        self.selected = None;
        self.failed = false;
        let dir = self.dir.clone();
        let hidden = self.hidden;
        self.pending = Some(self.worker.start(
            || {},
            move |stop, send| {
                send(read(&dir, hidden, stop));
            },
        ));
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn poll(&mut self) -> bool {
        let Some(task) = &self.pending else {
            return false;
        };
        match task.messages.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(entries)) => self.entries = entries,
            _ => self.failed = true,
        }
        self.pending = None;
        true
    }

    fn start(&self) -> usize {
        self.selected.unwrap_or(0) / PAGE * PAGE
    }

    pub fn heading(&self) -> String {
        let path = self.dir.to_string_lossy().replace(char::is_control, "�");
        let status = if self.busy() {
            "读取中…".into()
        } else if self.failed {
            "无法读取此目录".into()
        } else if self.entries.is_empty() {
            "没有子目录或图片".into()
        } else if self.entries.len() <= PAGE {
            return path;
        } else {
            format!(
                "第 {} / {} 页",
                self.start() / PAGE + 1,
                self.entries.len().div_ceil(PAGE)
            )
        };
        format!("{status}   ·   {path}")
    }

    pub fn navigation(&self) -> Vec<Item> {
        use Pick::*;
        [
            (Parent, "上一级"),
            (Home, "主目录"),
            (Hidden, "隐藏项"),
            (Previous, "上一页"),
            (Next, "下一页"),
        ]
        .into_iter()
        .filter(|(action, _)| match action {
            Parent => self.dir.parent().is_some(),
            Previous | Next => self.entries.len() > PAGE,
            _ => true,
        })
        .map(|(action, label)| Item {
            label: label.into(),
            action,
            selected: action == Hidden && self.hidden,
        })
        .collect()
    }

    pub fn rows(&self) -> impl Iterator<Item = Item> + '_ {
        self.entries
            .iter()
            .enumerate()
            .skip(self.start())
            .take(PAGE)
            .map(|(i, e)| {
                let kind = if e.folder { "目录" } else { "图片" };
                let label = name(&e.path).replace(char::is_control, "�");
                Item {
                    label: format!("{kind}    {label}"),
                    action: Pick::Click(i),
                    selected: self.selected == Some(i),
                }
            })
    }

    pub fn buttons(&self) -> &'static [(bool, &'static str)] {
        if self.busy() || self.failed {
            &[(false, "取消")]
        } else if self.selected.is_some() {
            &[(true, "打开"), (false, "取消")]
        } else {
            &[(true, "打开当前文件夹"), (false, "取消")]
        }
    }

    pub fn key(&self, key: &str) -> Option<Pick> {
        use Pick::*;
        let last = self.entries.len().saturating_sub(1);
        Some(match key {
            "home" => Select(0),
            "end" => Select(last),
            "up" | "arrowup" if self.selected == Some(0) => Clear,
            "up" | "arrowup" => Select(self.selected.map_or(last, |i| i.saturating_sub(1))),
            "down" | "arrowdown" => Select(self.selected.map_or(0, |i| (i + 1).min(last))),
            "pageup" | "page_up" => Previous,
            "pagedown" | "page_down" => Next,
            "backspace" | "left" | "arrowleft" => Parent,
            "right" | "arrowright" => Enter,
            "enter" | "return" | "kp_enter" => Accept,
            _ => return None,
        })
    }

    pub fn apply(&mut self, action: Pick) -> Option<PathBuf> {
        use Pick::*;
        let click = self.click.take();
        match action {
            Home => self.dir = home(),
            Parent => {
                if !self.dir.pop() {
                    return None;
                }
            }
            Hidden => self.hidden = !self.hidden,
            Next | Previous => {
                let start = self.start();
                let next = if action == Next {
                    start + PAGE
                } else {
                    start.saturating_sub(PAGE)
                };
                if next != start && next < self.entries.len() {
                    self.selected = Some(next);
                }
                return None;
            }
            Clear => {
                self.selected = None;
                return None;
            }
            Click(i) | Select(i) => {
                self.entries.get(i)?;
                if matches!(action, Click(_)) {
                    if self.selected == Some(i)
                        && click.is_some_and(|t| t.elapsed() < Duration::from_millis(450))
                    {
                        return self.apply(Enter);
                    }
                    self.click = Some(Instant::now());
                }
                self.selected = Some(i);
                return None;
            }
            Enter | Accept => {
                if self.busy() || self.failed {
                    return None;
                }
                let Some(i) = self.selected else {
                    return (action == Accept).then(|| self.dir.clone());
                };
                let entry = &self.entries[i];
                if action == Accept || !entry.folder {
                    return Some(entry.path.clone());
                }
                self.dir = entry.path.clone();
            }
        }
        self.reload();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(picker: &mut Picker) {
        let start = Instant::now();
        while picker.busy() {
            assert!(start.elapsed() < Duration::from_secs(5));
            if !picker.poll() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn navigation_always_shows_the_accepted_path() {
        use proptest::prelude::*;
        let dir = tempfile::tempdir().unwrap();
        let mut picker = Picker::new(dir.path()).unwrap();
        loaded(&mut picker);
        let picker = std::cell::RefCell::new(picker);
        proptest!(|(count in 0usize..55, keys in prop::collection::vec(0usize..8, 1..50))| {
            let mut picker = picker.borrow_mut();
            picker.apply(Pick::Clear);
            let path = |i| dir.path().join(format!("{i:02}\n.jpg"));
            picker.entries = (0..count).map(|i| Entry { path: path(i), folder: false }).collect();
            let mut cursor: Option<usize> = None;
            for k in keys {
                let key = ["home", "end", "up", "down", "pageup", "pagedown", "page_up", "page_down"][k];
                let action = picker.key(key).unwrap();
                picker.apply(action);
                let page = cursor.unwrap_or_default() / PAGE;
                cursor = match k {
                    _ if count == 0 => None,
                    0 => Some(0),
                    1 => Some(count - 1),
                    2 => cursor.unwrap_or(count).checked_sub(1),
                    3 => Some(cursor.map_or(0, |i| (i+1).min(count-1))),
                    4 | 6 if page > 0 => Some((page-1)*PAGE),
                    5 | 7 if page+1 < count.div_ceil(PAGE) => Some((page+1)*PAGE),
                    _ => cursor,
                };
                let expected = cursor.map_or_else(|| dir.path().to_owned(), path);
                prop_assert_eq!(picker.apply(Pick::Accept), Some(expected));
                let rows: Vec<_> = picker.rows().collect();
                prop_assert!(rows.len() <= PAGE);
                prop_assert!(rows.iter().all(|row| !row.label.contains(char::is_control)));
                prop_assert!(rows.iter().filter(|row| row.selected).map(|row| row.action)
                    .eq(cursor.map(Pick::Click)));
            }
        });
    }

    #[test]
    fn filters_and_pages_preserve_the_exact_selected_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for file in [".hidden.png", "manual.txt", "noextension"] {
            fs::write(root.join(file), []).unwrap();
        }
        for n in 0..=PAGE {
            fs::write(root.join(format!("{n:02}.JPEG")), []).unwrap();
        }
        let mut picker = Picker::new(root).unwrap();
        assert_eq!(picker.apply(Pick::Accept), None);
        loaded(&mut picker);
        assert_eq!(picker.apply(Pick::Accept).as_deref(), Some(root));
        assert_eq!(picker.rows().count(), PAGE);
        picker.apply(Pick::Next);
        assert_eq!(picker.rows().count(), 1);
        assert_eq!(
            picker.apply(Pick::Accept),
            Some(root.join(format!("{PAGE:02}.JPEG")))
        );
        picker.apply(Pick::Previous);
        picker.apply(Pick::Hidden);
        loaded(&mut picker);
        picker.apply(Pick::Select(0));
        assert_eq!(picker.apply(Pick::Accept), Some(root.join(".hidden.png")));
    }

    #[test]
    fn unreadable_and_superseded_directories_cannot_supply_a_selection() {
        let dir = tempfile::tempdir().unwrap();
        let mut picker = Picker::new(&dir.path().join("missing")).unwrap();
        loaded(&mut picker);
        assert_eq!(picker.apply(Pick::Accept), None);
        picker.apply(Pick::Parent);
        picker.apply(Pick::Hidden);
        loaded(&mut picker);
        assert_eq!(picker.apply(Pick::Accept).as_deref(), Some(dir.path()));
        assert_eq!(picker.apply(Pick::Click(usize::MAX)), None);
        assert_eq!(picker.rows().count(), 0);
    }
}
