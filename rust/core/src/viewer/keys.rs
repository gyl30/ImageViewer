use super::{Action::*, Viewer};
use crate::layout::{Key, SelectionScroll, scroll_step};

impl Viewer {
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool, alt: bool, preview: bool) -> bool {
        let key = key.to_ascii_lowercase();
        if self.dialog_key(preview, &key) {
            return true;
        }
        let action = match (key.as_str(), ctrl, shift) {
            ("o", true, _) if alt || preview => return false,
            ("o", true, true) => File,
            ("o", true, false) => Folder,
            ("left" | "arrowleft" | "backspace", _, _) if preview => Previous,
            ("right" | "arrowright" | "space" | " ", _, _) if preview => Next,
            ("home", _, _) if preview => First,
            ("end", _, _) if preview => Last,
            ("escape" | "esc", _, _) if preview && self.fullscreen() => Fullscreen,
            ("escape" | "esc", _, _) if preview => Close,
            (_, _, _) if alt && (preview || ctrl || shift) => return false,
            (k, _, _) if alt => match k.parse::<usize>() {
                Ok(i @ 1..=9) => Recent(i - 1),
                _ => return false,
            },
            ("f1", false, false) => Help(preview),
            ("delete", false, false) => {
                if preview {
                    Trash
                } else {
                    TrashSelection
                }
            }
            input if preview => match input {
                ("up" | "arrowup" | "down" | "arrowdown" | "pageup" | "pagedown", false, false) => {
                    let Some(p) = &self.preview else {
                        return false;
                    };
                    let direction = if key.ends_with("up") { 1. } else { -1. };
                    p.scroll_key(direction, key.starts_with("page"))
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
                ("=" | "equal", _, _) if !ctrl || shift => Zoom(1.2),
                ("-" | "minus", _, false) => Zoom(1. / 1.2),
                _ => return false,
            },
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
                    self.select(i, SelectionScroll::Reveal);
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
