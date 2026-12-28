//! 模态操作只由发起窗口响应。删除确认期间锁定路径，Enter 默认取消。
use super::{Action, Viewer, name, platform, shortcuts};
use std::{path::PathBuf, time::Instant};

#[derive(Debug)]
enum Content {
    Trash(PathBuf),
    TrashFailed(PathBuf),
    Shortcuts,
    Interval { value: String, selected: bool },
}

#[derive(Debug)]
pub struct Dialog {
    pub preview: bool,
    pub alternate: bool,
    content: Content,
}

impl Dialog {
    pub(super) fn trash(preview: bool, path: PathBuf) -> Self {
        Self {
            preview,
            alternate: false,
            content: Content::Trash(path),
        }
    }

    pub(super) fn help(preview: bool) -> Self {
        Self {
            preview,
            alternate: false,
            content: Content::Shortcuts,
        }
    }

    pub(super) fn interval(seconds: f64) -> Self {
        Self {
            preview: true,
            alternate: true,
            content: Content::Interval {
                value: seconds.to_string(),
                selected: true,
            },
        }
    }

    pub fn interval_input(&self) -> Option<&str> {
        match &self.content {
            Content::Interval { value, .. } => Some(value),
            _ => None,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.content {
            Content::Trash(_) => "移到回收站",
            Content::TrashFailed(_) => "移到回收站失败",
            Content::Shortcuts => "快捷键",
            Content::Interval { .. } => "播放间隔",
        }
    }

    pub fn rows(&self) -> Option<impl Iterator<Item = shortcuts::Row>> {
        matches!(self.content, Content::Shortcuts).then(|| shortcuts::rows(self.preview))
    }

    pub fn body(&self) -> String {
        match &self.content {
            Content::Trash(path) => format!("确认将“{}”移到回收站吗？", name(path)),
            Content::TrashFailed(path) => format!("无法将“{}”移到回收站。", name(path)),
            Content::Shortcuts => String::new(),
            Content::Interval { value, .. } => format!("每张图片显示的秒数（0.1 至 60）\n{value}"),
        }
    }

    pub fn buttons(&self) -> &'static [(bool, &'static str)] {
        match self.content {
            Content::TrashFailed(_) => &[(false, "确定")],
            Content::Trash(_) => &[(true, "移到回收站"), (false, "取消")],
            Content::Shortcuts => &[(false, "关闭")],
            Content::Interval { .. } => &[(true, "确定"), (false, "取消")],
        }
    }
}

impl Viewer {
    pub fn set_interval_input(&mut self, input: &str) {
        if let Some(Dialog {
            content: Content::Interval { value, selected },
            ..
        }) = &mut self.dialog
        {
            *value = input.to_owned();
            *selected = false;
        }
    }

    pub fn dialog(&self) -> Option<&Dialog> {
        self.dialog.as_ref()
    }

    pub fn dialog_key(&mut self, preview: bool, key: &str) -> bool {
        let Some(dialog) = &mut self.dialog else {
            return false;
        };
        if dialog.preview != preview {
            return true;
        }
        if let Content::Interval { value, selected } = &mut dialog.content {
            let digit = key.strip_prefix("kp_").unwrap_or(key);
            let input = match digit {
                "decimal" | "period" | "." | "," => Some("."),
                s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => Some(s),
                _ => None,
            };
            if input.is_some() || matches!(key, "backspace" | "delete") {
                if std::mem::take(selected) {
                    value.clear();
                }
                if let Some(input) = input {
                    if value.len() < 6 && !(input == "." && value.contains('.')) {
                        value.push_str(input);
                    }
                } else {
                    value.pop();
                }
                return true;
            }
        }
        match key {
            "tab" | "iso_left_tab" if dialog.buttons().len() > 1 => {
                dialog.alternate = !dialog.alternate
            }
            "left" | "arrowleft" => dialog.alternate = dialog.buttons()[0].0,
            "right" | "arrowright" => {
                dialog.alternate = dialog.buttons().last().is_some_and(|b| b.0)
            }
            "enter" | "return" | "space" | " " => {
                let alternate = dialog.alternate;
                self.dispatch(Action::Respond(alternate));
            }
            "escape" | "esc" => self.dispatch(Action::Respond(false)),
            _ => {}
        }
        true
    }

    pub(super) fn respond(&mut self, alternate: bool) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if let Some(preview) = &mut self.preview {
            preview.restart_slide(Instant::now());
        }
        if !alternate {
            return;
        }
        match &mut dialog.content {
            Content::Interval { value, selected } => {
                if let Some(seconds) = value.parse().ok().and_then(crate::view::interval_seconds) {
                    self.settings.preview.seconds = seconds;
                    self.notify(true, format!("播放间隔 {seconds} 秒"));
                } else {
                    *selected = true;
                    self.dialog = Some(dialog);
                }
            }
            Content::Shortcuts | Content::TrashFailed(_) => {}
            Content::Trash(path) => {
                if self.current(dialog.preview) != Some(path.as_path()) {
                    self.notify(dialog.preview, "选中图片已改变，已取消操作");
                    return;
                }
                match platform::trash(path) {
                    Ok(()) => self.remove(path),
                    Err(e) => {
                        eprintln!("无法移到回收站，{e}");
                        dialog.content = Content::TrashFailed(std::mem::take(path));
                        dialog.alternate = false;
                        self.dialog = Some(dialog);
                    }
                }
            }
        }
    }
}
