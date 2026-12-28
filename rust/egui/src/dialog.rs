use crate::{Action, catalog::name};
use eframe::egui::{self, Context, Ui};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, mpsc},
    task::{Poll, Wake, Waker},
};

struct Repaint(Context);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint_of(egui::ViewportId::ROOT);
    }
}

pub enum Dialog {
    Picker(Pin<Box<dyn Future<Output = Option<rfd::FileHandle>>>>),
    Help { offset: f32 },
    Interval { seconds: String, initial: bool },
    Confirm { path: PathBuf, initial: bool },
    Moving(mpsc::Receiver<(PathBuf, std::io::Result<()>)>),
    Error(String),
}

impl Dialog {
    pub fn picker(last_dir: &Path, folder: bool) -> Self {
        let mut dialog = rfd::AsyncFileDialog::new();
        if !last_dir.as_os_str().is_empty() {
            dialog = dialog.set_directory(last_dir);
        }
        if folder {
            Self::Picker(Box::pin(dialog.set_title("打开文件夹").pick_folder()))
        } else {
            Self::Picker(Box::pin(
                dialog
                    .set_title("打开图片")
                    .add_filter("图片", crate::media::FILE_EXTENSIONS)
                    .pick_file(),
            ))
        }
    }

    pub fn move_to_trash(ctx: &Context, path: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("trash".into())
            .spawn(move || {
                let result = crate::platform::trash(&path);
                if tx.send((path, result)).is_ok() {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            }) {
            Ok(_) => Self::Moving(rx),
            Err(error) => Self::Error(error.to_string()),
        }
    }

    pub fn show(&mut self, ctx: &Context, preview: bool) -> Option<Action> {
        let modal = egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            ui.add_space(6.);
            match self {
                Self::Picker(dialog) => {
                    let waker = Waker::from(Arc::new(Repaint(ctx.clone())));
                    return match dialog
                        .as_mut()
                        .poll(&mut std::task::Context::from_waker(&waker))
                    {
                        Poll::Ready(Some(file)) => Some(Action::Open(file.path().to_owned())),
                        Poll::Ready(None) => Some(Action::Dismiss),
                        Poll::Pending => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("正在选择路径…");
                            });
                            None
                        }
                    };
                }
                Self::Moving(rx) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("正在移到回收站…");
                    });
                    return match rx.try_recv() {
                        Ok((path, result)) => Some(Action::TrashResult(path, result)),
                        Err(mpsc::TryRecvError::Empty) => None,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            Some(Action::Notice("移到回收站时发生错误"))
                        }
                    };
                }
                Self::Help { offset } => {
                    if shortcuts(ui, preview, offset) {
                        return Some(Action::Dismiss);
                    }
                }
                Self::Interval { seconds, initial } => {
                    ui.set_width(250.);
                    ui.heading("播放间隔");
                    ui.label("每张图片显示的秒数（0.1 到 60 秒）");
                    let mut edit = egui::TextEdit::singleline(seconds).char_limit(16).show(ui);
                    if std::mem::take(initial) {
                        edit.response.request_focus();
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(seconds.chars().count()),
                        );
                        edit.state.cursor.set_char_range(Some(all));
                        edit.state.store(ui.ctx(), edit.response.id);
                    }
                    let value = seconds
                        .parse()
                        .ok()
                        .and_then(imageviewer_core::view::interval_seconds);
                    return ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("取消").clicked() {
                                return Some(Action::Dismiss);
                            }
                            if ui
                                .add_enabled(value.is_some(), egui::Button::new("确定"))
                                .clicked()
                                || ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                return value.map(Action::SetInterval);
                            }
                            None
                        })
                        .inner;
                }
                Self::Confirm { path, .. } => {
                    ui.set_max_width((ctx.content_rect().width() - 54.).clamp(240., 460.));
                    ui.heading("移到回收站");
                    ui.label(format!("确认将 “{}” 移到回收站吗？", name(path)));
                }
                Self::Error(message) => {
                    ui.heading("操作失败");
                    ui.label(message.as_str());
                }
            }
            let result = ui
                .allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        if let Self::Confirm { path, initial } = self {
                            let cancel = ui.button("取消");
                            let trash = ui.button("移到回收站");
                            if std::mem::take(initial) {
                                cancel.request_focus();
                            }
                            if cancel.clicked() {
                                return Some(Action::Dismiss);
                            }
                            if trash.clicked() {
                                return Some(Action::ConfirmTrash(path.clone()));
                            }
                        } else if matches!(self, Self::Error(_)) {
                            let ok = ui.button("确定");
                            if ok.clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                return Some(Action::Dismiss);
                            }
                        } else if ui.button("关闭").clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Enter))
                        {
                            return Some(Action::Dismiss);
                        }
                        None
                    },
                )
                .inner;
            ui.add_space(6.);
            result
        });
        if !matches!(self, Self::Picker(_) | Self::Moving(_)) && modal.should_close() {
            Some(Action::Dismiss)
        } else {
            modal.inner
        }
    }
}

fn shortcuts(ui: &mut Ui, preview: bool, offset: &mut f32) -> bool {
    use crate::ui::{active_theme, color, window};
    use egui::Key;
    use imageviewer_core::{theme::Theme, viewer::shortcuts};
    let theme = active_theme(ui.ctx());
    let palette = theme.palette();
    let rect = ui.ctx().content_rect();
    let width = (rect.width() - 54.).clamp(210., 580.);
    ui.set_width(width);
    if window::dialog_title(ui) {
        return true;
    }
    let height = (rect.height() - 178.).clamp(80., 760.);
    let step = 28.;
    let scope_width = 44.;
    let action_width = (width - scope_width - 36.) * 0.45;
    let keys_width = width - scope_width - action_width - 36.;
    let fill = if theme.is_classic() {
        egui::Color32::WHITE
    } else {
        color(palette.surface)
    };
    let row = |ui: &mut Ui, (scope, action, keys): shortcuts::Row, index: usize| {
        let header = index == 0;
        let bg = if header {
            color(palette.raised)
        } else if theme == Theme::Mac && index.is_multiple_of(2) {
            color(0xedf3fc)
        } else {
            fill
        };
        egui::Frame::NONE
            .fill(bg)
            .inner_margin(egui::Margin::symmetric(6, 4))
            .show(ui, |ui| {
                ui.set_width(width - 14.);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    for (text, w, fg) in [
                        (scope, scope_width, palette.accent),
                        (action, action_width, palette.text),
                        (keys, keys_width, palette.text),
                    ] {
                        let text = egui::RichText::new(text).color(color(if header {
                            palette.muted
                        } else {
                            fg
                        }));
                        ui.allocate_ui(egui::vec2(w, 20.), |ui| {
                            ui.set_width(w);
                            ui.set_min_height(20.);
                            ui.add(egui::Label::new(text).wrap())
                        });
                    }
                });
            });
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke((1., color(palette.border)))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            row(ui, ("范围", "操作", "快捷键"), 0);
            let result = egui::ScrollArea::vertical()
                .max_height(height)
                .animated(false)
                .vertical_scroll_offset(*offset)
                .show(ui, |ui| {
                    let mut previous = "";
                    for (i, (scope, action, keys)) in shortcuts::rows(preview).enumerate() {
                        row(
                            ui,
                            (if previous == scope { "" } else { scope }, action, keys),
                            i + 1,
                        );
                        previous = scope;
                    }
                    let extent = ui.min_rect().height();
                    let delta = ui.input(|i| {
                        [
                            (Key::ArrowUp, step),
                            (Key::ArrowDown, -step),
                            (Key::PageUp, height),
                            (Key::PageDown, -height),
                            (Key::Home, extent),
                            (Key::End, -extent),
                        ]
                        .into_iter()
                        .find_map(|(key, dy)| i.key_pressed(key).then_some(dy))
                    });
                    if let Some(dy) = delta {
                        ui.scroll_with_delta(egui::vec2(0., dy));
                    }
                });
            *offset = result.state.offset.y;
        });
    false
}
