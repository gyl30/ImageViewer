mod controls;
#[cfg(test)]
mod tests;
mod view;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use crate::{Action, catalog::name, media::Frame};
use controls::Command;
use eframe::egui::{
    self, Align, ColorImage, Context, CursorIcon, Event, Layout, MouseWheelUnit, Panel, Popup,
    Sense, TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand,
};
use imageviewer_core::layout::{BarHeights, CURSOR_HIDE_DELAY, reveal_bars};
use imageviewer_core::view::PreviewSettings;
use view::{Change, MeshView, Mode, View};
enum Content {
    Loading(Instant),
    Image {
        texture: TextureHandle,
        status: String,
    },
    Failed(String),
}

impl Default for Content {
    fn default() -> Self {
        Self::Loading(Instant::now())
    }
}

#[derive(Default)]
enum Slideshow {
    #[default]
    Stopped,
    Playing {
        since: Option<f64>,
    },
}

impl Slideshow {
    fn playing(&self) -> bool {
        matches!(self, Self::Playing { .. })
    }

    fn advance(
        &mut self,
        ctx: &Context,
        settings: &PreviewSettings,
        index: usize,
        count: usize,
        waiting: bool,
    ) -> Option<Command> {
        let Self::Playing { since } = self else {
            return None;
        };
        if waiting {
            *since = None;
            return None;
        }
        let now = ctx.input(|i| i.time);
        let elapsed = now - *since.get_or_insert(now);
        let seconds = if (1..=60).contains(&settings.seconds) {
            settings.seconds
        } else {
            3
        };
        let interval = f64::from(seconds);
        if elapsed < interval {
            ctx.request_repaint_after(Duration::from_secs_f64(interval - elapsed));
            return None;
        }
        *since = None;
        if index + 1 < count {
            return Some(Command::Next);
        }
        if !settings.looping {
            *self = Self::Stopped;
            ctx.request_repaint();
        } else if count > 1 {
            return Some(Command::First);
        } else {
            *since = Some(now);
            ctx.request_repaint_after(Duration::from_secs_f64(interval));
        }
        None
    }
}

#[derive(Default)]
pub struct Preview {
    content: Content,
    title: String,
    view: View,
    slideshow: Slideshow,
    notice: Option<(Instant, &'static str)>,
    wheel_remainder: f32,
    last_page: Option<Instant>,
    last_motion: Option<Instant>,
    reveal: bool,
    was_maximized: bool,
}

impl Preview {
    pub fn loaded(&mut self, ctx: &Context, frame: Frame) {
        let image = ColorImage::from_rgba_unmultiplied(
            [
                frame.pixels.width() as usize,
                frame.pixels.height() as usize,
            ],
            frame.pixels.as_raw(),
        );
        if let Content::Image { texture, .. } = &mut self.content {
            texture.set(image, TextureOptions::LINEAR);
        } else {
            self.content = Content::Image {
                texture: ctx.load_texture("preview", image, TextureOptions::LINEAR),
                status: frame.status,
            };
        }
    }

    pub fn failed(&mut self, error: String) {
        self.content = Content::Failed(error);
    }

    pub fn reset(&mut self) {
        self.content = Content::default();
        self.view = View::default();
        self.notice = None;
        self.wheel_remainder = 0.;
        if self.slideshow.playing() {
            self.slideshow = Slideshow::Playing { since: None };
        }
    }

    fn update_title(&mut self, ctx: &Context, path: &Path, index: usize, count: usize) {
        let file = name(path);
        let title = match &self.content {
            Content::Loading(_) => format!("正在打开 {file}…"),
            Content::Failed(_) => "加载图片失败".into(),
            Content::Image { texture, .. } => {
                let [w, h] = texture.size();
                format!("Viewer - {file} ({w}x{h}) [{}/{count}]", index + 1)
            }
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn bars_visible(&mut self, ctx: &Context, fullscreen: bool) -> bool {
        if !fullscreen {
            self.last_motion = None;
            self.reveal = false;
            return true;
        }
        let pointer = ctx.input(|i| {
            (!i.pointer.any_down() && i.pointer.delta() != Vec2::ZERO)
                .then(|| i.pointer.hover_pos())
                .flatten()
        });
        if let Some(pos) = pointer {
            self.last_motion = Some(Instant::now());
            if !Popup::is_any_open(ctx)
                && let Some(show) = reveal_bars(pos.y)
            {
                self.reveal = show;
            }
        }
        let idle = self.last_motion.get_or_insert_with(Instant::now).elapsed();
        if idle < CURSOR_HIDE_DELAY {
            ctx.request_repaint_after(CURSOR_HIDE_DELAY - idle);
        }
        self.reveal
    }

    fn toggle_fullscreen(&mut self, ctx: &Context, fullscreen: bool) {
        if !fullscreen {
            self.was_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        }
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
        if fullscreen && self.was_maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
    }

    fn pointer(&mut self, response: &egui::Response, overflow: Vec2) -> Option<Command> {
        if response.dragged_by(egui::PointerButton::Primary) {
            self.view.offset += response.drag_delta();
            response.ctx.set_cursor_icon(CursorIcon::Grabbing);
            return None;
        }
        if !response.hovered() {
            return None;
        }
        let hidden = self
            .last_motion
            .is_some_and(|time| time.elapsed() >= CURSOR_HIDE_DELAY);
        response.ctx.set_cursor_icon(if hidden {
            CursorIcon::None
        } else {
            CursorIcon::Grab
        });
        if response.double_clicked() {
            return Some(Command::View(Change::ToggleSize));
        }
        response
            .ctx
            .input(|i| controls::pointer(i).or_else(|| self.wheel(i, overflow)))
    }

    fn wheel(&mut self, input: &egui::InputState, overflow: Vec2) -> Option<Command> {
        for event in &input.events {
            if let Event::Zoom(factor) = event {
                return Some(Command::View(Change::Zoom(*factor)));
            }
            let Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            let turns = match unit {
                MouseWheelUnit::Point => *delta / 60.,
                MouseWheelUnit::Line | MouseWheelUnit::Page => *delta,
            };
            if modifiers.ctrl || modifiers.command {
                return Some(Command::View(Change::Zoom(1.2_f32.powf(turns.y))));
            }
            if overflow.max_elem() > 0.5 || !modifiers.is_none() {
                self.wheel_remainder = 0.;
                if modifiers.shift || overflow.y <= 0.5 {
                    self.view.offset.x += (turns.x + turns.y) * 60.;
                } else {
                    self.view.offset += turns * 60.;
                }
            } else if self
                .last_page
                .is_none_or(|time| time.elapsed() >= Duration::from_millis(150))
            {
                if self.wheel_remainder * turns.y < 0. {
                    self.wheel_remainder = 0.;
                }
                self.wheel_remainder += turns.y;
                if self.wheel_remainder.abs() >= 1. {
                    self.last_page = Some(Instant::now());
                    self.wheel_remainder = 0.;
                    return Some(if turns.y > 0. {
                        Command::Previous
                    } else {
                        Command::Next
                    });
                }
            }
        }
        None
    }

    fn status(&mut self, ui: &mut Ui, scale: f32) {
        if let Some((time, _)) = self.notice {
            let remaining = Duration::from_secs(2).saturating_sub(time.elapsed());
            if remaining.is_zero() {
                self.notice = None;
            } else {
                ui.ctx().request_repaint_after(remaining);
            }
        }
        let text = match (&self.content, self.notice) {
            (_, Some((_, notice))) => notice,
            (Content::Image { status, .. }, _) => status,
            (Content::Loading(start), _) => {
                let wait = Duration::from_millis(200).saturating_sub(start.elapsed());
                if wait.is_zero() {
                    &self.title
                } else {
                    ui.ctx().request_repaint_after(wait);
                    ""
                }
            }
            (Content::Failed(_), _) => "",
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if matches!(self.content, Content::Image { .. }) {
                ui.label(format!("{:.0}%", scale * 100.));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(text);
            });
        });
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        path: &Path,
        index: usize,
        count: usize,
        settings: &mut PreviewSettings,
        blocked: bool,
    ) -> Option<Action> {
        let ctx = ui.ctx().clone();
        self.update_title(&ctx, path, index, count);
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let bars = self.bars_visible(&ctx, fullscreen);
        let mut command = None;
        let interactive = !blocked && !Popup::is_any_open(&ctx);
        let playing = self.slideshow.playing();
        if bars {
            Panel::top("preview_toolbar")
                .exact_size(BarHeights::PREVIEW.toolbar)
                .show(ui, |ui| {
                    ui.add_enabled_ui(!blocked, |ui| {
                        controls::toolbar(
                            ui,
                            settings,
                            index,
                            count,
                            playing,
                            fullscreen,
                            &mut command,
                        )
                    });
                });
        }
        if interactive && command.is_none() && !Popup::is_any_open(&ctx) {
            command = ctx.input(|i| controls::shortcut(i, fullscreen));
        }
        let size = match &self.content {
            Content::Image { texture, .. } => texture.size_vec2(),
            _ => Vec2::ZERO,
        };
        ui.spacing_mut().item_spacing.y = 0.;
        let mut available = ui.available_size();
        if bars {
            available.y = (available.y - BarHeights::PREVIEW.status).max(1.);
        }
        let (rect, response) = ui.allocate_exact_size(available, Sense::click_and_drag());
        let scale = self.view.scale(settings.mode, size, available);

        if !blocked {
            response.context_menu(|ui| {
                controls::menu_area(ui, |ui| {
                    controls::context_menu(ui, settings.mode, playing, fullscreen, &mut command)
                });
            });
        }
        if interactive && command.is_none() {
            let overflow = self.view.size(size) * scale - available;
            command = self.pointer(&response, overflow);
        }
        let waiting =
            !interactive || matches!(self.content, Content::Loading(_)) || Popup::is_any_open(&ctx);
        let command = command.or_else(|| {
            self.slideshow
                .advance(&ctx, settings, index, count, waiting)
        });
        let mut action = None;
        if let Some(command) = command {
            ctx.request_repaint();
            match command {
                Command::Scroll(key) => {
                    use egui::Key;
                    let distance = if matches!(key, Key::PageUp | Key::PageDown) {
                        available.y
                    } else {
                        imageviewer_core::layout::scroll_step(available.y)
                    };
                    self.view.offset.y += if matches!(key, Key::ArrowUp | Key::PageUp) {
                        distance
                    } else {
                        -distance
                    };
                }
                Command::View(change) => {
                    let anchor = response.hover_pos().unwrap_or(rect.center()) - rect.center();
                    if matches!(change, Change::Mode(_))
                        || matches!(self.content, Content::Image { .. })
                    {
                        self.view.change(change, &mut settings.mode, scale, anchor);
                    }
                }
                Command::Back => action = Some(Action::ClosePreview),
                Command::First => action = Some(Action::Navigate(0)),
                Command::Last => action = Some(Action::Navigate(count - 1)),
                Command::Next if index + 1 < count => action = Some(Action::Navigate(index + 1)),
                Command::Previous if index > 0 => action = Some(Action::Navigate(index - 1)),
                Command::Next => self.notice = Some((Instant::now(), "已经是最后一张")),
                Command::Previous => self.notice = Some((Instant::now(), "已经是第一张")),
                Command::Fullscreen => self.toggle_fullscreen(&ctx, fullscreen),
                Command::Play => {
                    self.slideshow = if self.slideshow.playing() {
                        Slideshow::Stopped
                    } else {
                        Slideshow::Playing { since: None }
                    }
                }
                Command::Copy => {
                    ctx.copy_text(path.to_string_lossy().into_owned());
                    self.notice = Some((Instant::now(), "已复制图片路径"));
                }
                Command::Help => action = Some(Action::Help),
                Command::Theme => action = Some(Action::Theme),
                Command::Reveal => action = Some(Action::Reveal(path.to_owned())),
                Command::Trash => action = Some(Action::Trash(path.to_owned())),
            }
        }
        self.draw(ui, rect, settings.mode, size, bars);
        action
    }

    fn draw(&mut self, ui: &mut Ui, rect: egui::Rect, mode: Mode, size: Vec2, bars: bool) {
        let scale = self.view.scale(mode, size, rect.size());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., ui.visuals().panel_fill);
        match &self.content {
            Content::Image { texture, .. } => {
                let mesh = self
                    .view
                    .mesh(texture.id(), rect, self.view.size(size) * scale);
                painter.add(mesh);
            }
            Content::Failed(message) => {
                let text = painter.layout(
                    message.clone(),
                    egui::FontId::proportional(17.),
                    ui.visuals().text_color(),
                    rect.width() * 0.8,
                );
                painter.galley(
                    rect.center() - text.size() * 0.5,
                    text,
                    ui.visuals().text_color(),
                );
            }
            Content::Loading(_) => {}
        }
        if bars {
            Panel::bottom("preview_status")
                .exact_size(BarHeights::PREVIEW.status)
                .show(ui, |ui| self.status(ui, scale));
        }
    }
}
