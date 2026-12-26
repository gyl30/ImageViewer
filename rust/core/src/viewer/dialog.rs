//! 模态操作只由发起窗口响应。确认期间锁定路径，Enter 默认取消。
use super::{Action, Viewer, name, platform, shortcuts};
use std::path::PathBuf;

#[derive(Debug)]
enum Content {
    Trash(PathBuf),
    Shortcuts { preview: bool },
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
            content: Content::Shortcuts { preview },
        }
    }

    pub fn title(&self) -> &'static str {
        match self.content {
            Content::Trash(_) => "移到回收站",
            Content::Shortcuts { preview: false } => "图库快捷键",
            Content::Shortcuts { preview: true } => "预览快捷键",
        }
    }

    pub fn rows(&self) -> Option<impl Iterator<Item = (&'static str, &'static str)>> {
        let entries = match self.content {
            Content::Shortcuts { preview: true } => shortcuts::PREVIEW,
            Content::Shortcuts { preview: false } => shortcuts::GALLERY,
            Content::Trash(_) => return None,
        };
        Some(entries.iter().chain(shortcuts::COMMON).copied())
    }

    pub fn body(&self) -> String {
        match &self.content {
            Content::Trash(path) => format!("确认将“{}”移到回收站吗？", name(path)),
            Content::Shortcuts { .. } => String::new(),
        }
    }

    pub fn buttons(&self) -> [(bool, &'static str); 2] {
        match self.content {
            Content::Trash(_) => [(true, "移到回收站"), (false, "取消")],
            Content::Shortcuts { preview: false } => [(true, "预览快捷键"), (false, "关闭")],
            Content::Shortcuts { preview: true } => [(true, "图库快捷键"), (false, "关闭")],
        }
    }
}

impl Viewer {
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
        match key {
            "tab" | "iso_left_tab" => dialog.alternate = !dialog.alternate,
            "left" | "arrowleft" => dialog.alternate = dialog.buttons()[0].0,
            "right" | "arrowright" => dialog.alternate = dialog.buttons()[1].0,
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
        if !alternate {
            return;
        }
        match &mut dialog.content {
            Content::Shortcuts { preview } => {
                *preview = !*preview;
                dialog.alternate = false;
                self.dialog = Some(dialog);
            }
            Content::Trash(path) => {
                if self.current(dialog.preview) != Some(path.as_path()) {
                    self.notify("选中图片已改变，已取消操作");
                    return;
                }
                match platform::trash(path) {
                    Ok(()) => self.remove(path),
                    Err(e) => self.notify(format!("无法移到回收站，{e}")),
                }
            }
        }
    }
}
