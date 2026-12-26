use super::{Action::*, Viewer};
use crate::layout::Key;

pub const HELP: &str = "打开文件夹   Ctrl+O\n打开图片   Ctrl+Shift+O\n最近打开   Ctrl+Alt+O\n打开最近项目   Alt+1…9\n选择图片   方向键、Home、End\n打开选择   Enter、空格\n上一张 / 下一张   ← / →、H / L\n缩放   + / -、Ctrl+滚轮\n适应窗口 / 原始大小 / 适应宽度   Ctrl+0 / 1 / 2\n左转 / 右转   Ctrl+L / R\n水平 / 垂直翻转   Ctrl+H / Ctrl+Shift+H\n幻灯片   F5\n全屏   F11\n返回   Esc\n移到回收站   Delete";

impl Viewer {
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool, alt: bool, preview: bool) -> bool {
        let key = key.to_ascii_lowercase();
        let action = match (key.as_str(), ctrl) {
            ("o", true) if alt => return false,
            ("o", true) if shift => File,
            ("o", true) => Folder,
            ("f1", _) => Help,
            (k, _) if alt => match k.parse::<usize>() {
                Ok(i @ 1..=9) => Recent(i - 1),
                _ => return false,
            },
            ("delete", false) => {
                if preview {
                    Trash
                } else {
                    TrashSelection
                }
            }
            (k, _) if preview => match (k, ctrl) {
                ("left" | "arrowleft" | "backspace" | "h", false) => Previous,
                ("right" | "arrowright" | "space" | " " | "l", false) => Next,
                ("home", false) => First,
                ("end", false) => Last,
                ("escape" | "esc", false) if self.fullscreen() => Fullscreen,
                ("escape" | "esc" | "q", false) => Close,
                ("f11" | "f", false) => Fullscreen,
                ("f5", false) => Slideshow,
                ("l", true) => RotateLeft,
                ("r", true) => RotateRight,
                ("h", true) if shift => FlipV,
                ("h", true) => FlipH,
                ("0", _) => Fit,
                ("1", true) => Original,
                ("2", true) => FitWidth,
                ("+" | "=" | "plus" | "equal", _) => Zoom(1.2),
                ("-" | "minus", _) => Zoom(1. / 1.2),
                _ => return false,
            },
            ("enter" | "return" | "space" | " ", false) => match self.selection {
                Some(i) => Preview(i),
                None => return false,
            },
            ("j", false) => Scroll(40.),
            ("k", false) => Scroll(-40.),
            ("g", false) => Scroll(if shift {
                self.layout.height
            } else {
                -self.layout.height
            }),
            ("pageup", false) => Scroll(-self.viewport.height()),
            ("pagedown", false) => Scroll(self.viewport.height()),
            (k, false) => {
                let key = match k {
                    "left" | "arrowleft" => Key::ArrowLeft,
                    "right" | "arrowright" => Key::ArrowRight,
                    "up" | "arrowup" => Key::ArrowUp,
                    "down" | "arrowdown" => Key::ArrowDown,
                    "home" => Key::Home,
                    "end" => Key::End,
                    _ => return false,
                };
                if let Some(i) = self.layout.neighbor(self.selection, key, self.viewport) {
                    self.select(i);
                }
                return true;
            }
            _ => return false,
        };
        self.dispatch(action);
        true
    }
}
