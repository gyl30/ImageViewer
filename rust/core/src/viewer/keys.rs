use super::{Action::*, Viewer};
use crate::layout::Key;

impl Viewer {
    pub fn key(&mut self, key: &str, ctrl: bool, shift: bool, alt: bool, preview: bool) -> bool {
        let key = key.to_ascii_lowercase();
        if self.dialog_key(preview, &key) {
            return true;
        }
        let action = match (key.as_str(), ctrl, shift) {
            ("o", true, _) if alt => return false,
            ("o", true, true) => File,
            ("o", true, false) => Folder,
            ("f1", false, false) => Help(preview),
            (k, _, _) if alt => match k.parse::<usize>() {
                Ok(i @ 1..=9) => Recent(i - 1),
                _ => return false,
            },
            ("delete", false, false) => {
                if preview {
                    Trash
                } else {
                    TrashSelection
                }
            }
            input if preview => match input {
                ("left" | "arrowleft" | "backspace", _, _) | ("h", false, false) => Previous,
                ("right" | "arrowright" | "space" | " ", _, _) | ("l", false, false) => Next,
                ("home", _, _) => First,
                ("end", _, _) => Last,
                ("escape" | "esc", false, _) if self.fullscreen() => Fullscreen,
                ("escape" | "esc", false, _) | ("q", false, false) => Close,
                ("f11" | "f", false, false) => Fullscreen,
                ("f5", false, false) => Slideshow,
                ("l", true, _) => RotateLeft,
                ("r", true, _) => RotateRight,
                ("h", true, true) => FlipV,
                ("h", true, false) => FlipH,
                ("0", _, _) => Fit,
                ("1", true, _) => Original,
                ("2", true, _) => FitWidth,
                ("+" | "=" | "plus" | "equal", _, _) => Zoom(1.2),
                ("-" | "minus", _, _) => Zoom(1. / 1.2),
                _ => return false,
            },
            ("enter" | "return" | "space" | " ", false, false) => match self.selection {
                Some(i) => Preview(i),
                None => return false,
            },
            ("j", false, false) => Scroll(40.),
            ("k", false, false) => Scroll(-40.),
            ("g", false, true) => Scroll(self.layout.height),
            ("g", false, false) => Scroll(-self.layout.height),
            ("pageup", false, _) => Scroll(-self.viewport.height()),
            ("pagedown", false, _) => Scroll(self.viewport.height()),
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
