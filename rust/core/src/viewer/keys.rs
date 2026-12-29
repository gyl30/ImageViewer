use super::{Action, Action::*, Viewer};
use crate::layout::{Key, SelectionScroll, scroll_step};

/// 各后端可能上报问号字符、按键名或带 Shift 的斜杠。
pub fn help_shortcut(key: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
    !ctrl
        && !alt
        && match key {
            "?" | "question" | "questionmark" => true,
            "/" | "slash" => shift,
            _ => false,
        }
}

impl Viewer {
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool, alt: bool, preview: bool) -> bool {
        let key = key.to_ascii_lowercase();
        if self.dialog_key(preview, &key) {
            return true;
        }
        let action = match (key.as_str(), ctrl, shift) {
            _ if preview => {
                let Some(action) = preview_shortcut(&key, ctrl, shift, alt, self.fullscreen())
                else {
                    return false;
                };
                if matches!(action, ScrollPreview { .. }) && !self.has_preview() {
                    return false;
                }
                action
            }
            _ if alt && (ctrl || shift) => return false,
            (k, _, _) if alt => match k.parse::<usize>() {
                Ok(i @ 1..=9) => Recent(i - 1),
                _ => return false,
            },
            ("o", true, _) => Choose,
            _ if help_shortcut(&key, ctrl, shift, alt) => Help(false),
            ("delete", false, false) => TrashSelection,
            ("enter" | "return" | "space" | " ", false, false) => match self.selection {
                Some(i) => Preview(i),
                None => return false,
            },
            ("j", false, false) => Scroll(scroll_step(self.viewport.height())),
            ("k", false, false) => Scroll(-scroll_step(self.viewport.height())),
            ("g", false, true) => Scroll(self.layout.height),
            ("g", false, false) => Scroll(-self.layout.height),
            ("pageup", false, false) => Scroll(-self.viewport.height()),
            ("pagedown", false, false) => Scroll(self.viewport.height()),
            (k, false, false) => {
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
                    self.user_select(Some(i), Some(SelectionScroll::Reveal));
                }
                return true;
            }
            _ => return false,
        };
        let action = match (action, self.preview.as_ref().and_then(|p| p.pointer)) {
            (Zoom(factor), Some(point)) => ZoomAt(factor, point),
            (action, _) => action,
        };
        self.dispatch(action);
        true
    }
}

/// 各后端先将按键名转成小写。翻图和退出键在检查修饰键之前处理。
pub fn preview_shortcut(
    key: &str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    fullscreen: bool,
) -> Option<Action> {
    Some(match (key, ctrl, shift) {
        ("left" | "arrowleft" | "backspace", _, _) => Previous,
        ("right" | "arrowright" | "space" | " ", _, _) => Next,
        ("home", _, _) => First,
        ("end", _, _) => Last,
        ("escape" | "esc", _, _) if fullscreen => Fullscreen,
        ("escape" | "esc", _, _) => Close,
        _ if alt => return None,
        _ if help_shortcut(key, ctrl, shift, alt) => Help(true),
        ("delete", false, false) => Trash,
        ("up" | "arrowup" | "down" | "arrowdown" | "pageup" | "pagedown", false, false) => {
            ScrollPreview {
                up: key.ends_with("up"),
                page: key.starts_with("page"),
            }
        }
        ("h", false, false) => Previous,
        ("l", false, false) => Next,
        ("q", false, false) => Close,
        ("f11" | "f", false, false) => Fullscreen,
        ("f5", false, false) => Slideshow,
        ("l", true, false) => RotateLeft,
        ("r", true, false) => RotateRight,
        ("h", true, true) => FlipV,
        ("h", true, false) => FlipH,
        ("0", _, false) => Fit,
        ("1", true, false) => Original,
        ("2", true, false) => FitWidth,
        ("+" | "plus", _, _) => Zoom(1.2),
        ("=" | "equal" | "equals", _, _) if !ctrl || shift => Zoom(1.2),
        ("-" | "minus", _, false) => Zoom(1. / 1.2),
        _ => return None,
    })
}
