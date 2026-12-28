use crate::{Action, catalog::name};
use eframe::egui::{self, Context, Ui};
use imageviewer_core::{picker::Picker, viewer::shortcuts::Panel};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

pub enum Dialog {
    Picker(Box<Picker>),
    Help { offset: f32, panel: Panel },
    Interval { seconds: String, initial: bool },
    Confirm { path: PathBuf, initial: bool },
    Moving(mpsc::Receiver<(PathBuf, std::io::Result<()>)>),
    Error(String),
}

impl Dialog {
    pub fn picker(last_dir: &Path) -> Self {
        match Picker::new(last_dir) {
            Ok(picker) => Self::Picker(Box::new(picker)),
            Err(e) => Self::Error(format!("无法打开选择窗口，{e}")),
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
        let mut modal = egui::Modal::new(egui::Id::new("dialog"));
        let window = ctx.content_rect().size().into();
        if let Self::Help { panel, .. } = self {
            let b = panel.bounds(window);
            modal.area = modal
                .area
                .anchor(egui::Align2::LEFT_TOP, egui::vec2(b.x, b.y));
        }
        let modal = modal.show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            ui.add_space(6.);
            match self {
                Self::Picker(dialog) => return choose(ui, dialog),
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
                Self::Help { offset, panel } => {
                    if shortcuts(ui, preview, offset, *panel) {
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
            if let Self::Help { panel, .. } = self {
                let bounds = panel.bounds(window);
                for (edge, z) in bounds.zones() {
                    let pos = ctx.content_rect().min + egui::vec2(z.x, z.y);
                    let zone = egui::Rect::from_min_size(pos, egui::vec2(z.width, z.height));
                    let cursor = match edge {
                        [0, _] => egui::CursorIcon::ResizeVertical,
                        [_, 0] => egui::CursorIcon::ResizeHorizontal,
                        [x, y] if x == y => egui::CursorIcon::ResizeNwSe,
                        _ => egui::CursorIcon::ResizeNeSw,
                    };
                    let response = ui
                        .interact(zone, ui.id().with(edge), egui::Sense::drag())
                        .on_hover_cursor(cursor);
                    if response.dragged() {
                        *panel = bounds.resize(edge, response.drag_delta().into(), window);
                        ctx.request_repaint();
                    }
                }
            }
            result
        });
        if !matches!(self, Self::Moving(_)) && modal.should_close() {
            Some(Action::Dismiss)
        } else {
            modal.inner
        }
    }
}

fn shortcuts(ui: &mut Ui, preview: bool, offset: &mut f32, panel: Panel) -> bool {
    use crate::ui::{active_theme, color, window};
    use egui::Key;
    use imageviewer_core::{theme::Theme, viewer::shortcuts};
    let theme = active_theme(ui.ctx());
    let palette = theme.palette();
    let rect = ui.ctx().content_rect();
    let bounds = panel.bounds(rect.size().into());
    let margin = egui::Frame::popup(ui.style()).total_margin().sum();
    let width = (bounds.width - margin.x).max(1.);
    ui.set_height((bounds.height - margin.y - 6.).max(1.));
    ui.set_width(width);
    if window::dialog_title(ui, "快捷键") {
        return true;
    }
    let footer = ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 2. + 8.;
    let height = (ui.available_height() - footer).max(1.);
    let step = 32.;
    let fill = if theme.is_classic() {
        egui::Color32::WHITE
    } else {
        color(palette.surface)
    };
    let border = (1., color(palette.border));
    egui::Frame::NONE.fill(fill).stroke(border).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        let result = egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .animated(false)
            .vertical_scroll_offset(*offset)
            .show(ui, |ui| {
                let line = |bg| {
                    egui::Frame::NONE
                        .fill(bg)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                };
                for (i, (first, (scope, action, keys))) in
                    shortcuts::grouped(shortcuts::rows(preview)).enumerate()
                {
                    if first {
                        line(color(palette.raised)).show(ui, |ui| {
                            ui.set_width(width - 22.);
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 24.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| ui.strong(scope),
                            );
                        });
                    }
                    let bg = if theme == Theme::Mac && i % 2 == 1 {
                        color(0xedf3fc)
                    } else {
                        fill
                    };
                    line(bg).show(ui, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(width - 28., 24.),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 5.;
                                for key in keys.rsplit(" / ") {
                                    if scope == "鼠标操作" {
                                        ui.label(key);
                                    } else {
                                        egui::Frame::NONE
                                            .fill(color(palette.raised))
                                            .stroke(border)
                                            .corner_radius(4)
                                            .inner_margin(egui::Margin::symmetric(6, 2))
                                            .show(ui, |ui| {
                                                ui.set_min_width(10.);
                                                ui.label(
                                                    egui::RichText::new(key)
                                                        .size(13.)
                                                        .color(color(palette.text)),
                                                );
                                            });
                                    }
                                }
                                ui.allocate_ui_with_layout(
                                    ui.available_size(),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| ui.add(egui::Label::new(action).wrap()),
                                );
                            },
                        );
                    });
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

fn choose(ui: &mut Ui, picker: &mut Picker) -> Option<Action> {
    use egui::{Button, Key};
    let rect = ui.ctx().content_rect();
    ui.set_width((rect.width() - 48.).clamp(220., 580.));
    if crate::ui::window::dialog_title(ui, "打开图片或文件夹") {
        return Some(Action::Dismiss);
    }
    picker.poll();
    let key = ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key {
                key, pressed: true, ..
            } => picker.key(&key.name().to_ascii_lowercase()),
            _ => None,
        })
    });
    if let Some(key) = key
        && let Some(path) = picker.apply(key)
    {
        return Some(Action::Open(path));
    }
    if picker.busy() {
        ui.ctx().request_repaint_after(Duration::from_millis(20));
    }
    let mut input = None;
    ui.add(egui::Label::new(picker.heading()).truncate());
    ui.horizontal_wrapped(|ui| {
        for item in picker.navigation() {
            if ui
                .add(Button::selectable(item.selected, item.label))
                .clicked()
            {
                input = Some(item.action);
            }
        }
    });
    let height = (rect.height() - 210.).clamp(60., 290.);
    egui::ScrollArea::vertical()
        .max_height(height)
        .show(ui, |ui| {
            ui.set_min_height(height);
            ui.spacing_mut().item_spacing.y = 1.;
            for item in picker.rows() {
                let row = ui.add(
                    Button::selectable(item.selected, item.label)
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), 26.)),
                );
                if item.selected && key.is_some() {
                    row.scroll_to_me(None);
                }
                if row.clicked() {
                    input = Some(item.action);
                }
            }
        });
    let mut cancel = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        for &(accept, label) in picker.buttons().iter().rev() {
            if ui.button(label).clicked() {
                if accept {
                    input = Some(imageviewer_core::picker::Pick::Accept);
                } else {
                    cancel = true;
                }
            }
        }
    });
    if cancel || ui.input(|i| i.key_pressed(Key::Escape)) {
        return Some(Action::Dismiss);
    }
    if let Some(input) = input {
        ui.ctx().request_repaint();
        return picker.apply(input).map(Action::Open);
    }
    None
}
