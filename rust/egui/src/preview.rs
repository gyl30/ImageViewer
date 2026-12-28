mod controls;
#[cfg(test)]
mod tests;
mod view;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use crate::ui::{menu, window};
use crate::{Action, catalog::name, media::Frame};
use controls::Command;
use eframe::egui::{
    self, Align, Context, CursorIcon, Event, Layout, MouseWheelUnit, Popup, Sense, Ui, Vec2,
    ViewportCommand,
};
use imageviewer_core::layout::{BarHeights, CURSOR_HIDE_DELAY, reveal_bars};
use imageviewer_core::view::{PreviewSettings, zoom_label};
use imageviewer_core::viewer::{Controls, Notice, PreviewControls};
use view::{Change, Mode, PreviewTexture, View};

enum Content {
    Loading(Instant),
    Image {
        texture: PreviewTexture,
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
        let interval = settings.seconds;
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
    pub wheel_buttons: bool,
    zoom_lines: imageviewer_core::platform::X11Wheel,
    content: Content,
    title: String,
    view: View,
    slideshow: Slideshow,
    notice: Option<Notice>,
    wheel_remainder: f32,
    last_page: Option<Instant>,
    last_motion: Option<Instant>,
    reveal: bool,
    was_maximized: bool,
}

impl Preview {
    pub fn loaded(&mut self, ctx: &Context, frame: Frame) {
        let previous = match &mut self.content {
            Content::Image { texture, .. } => Some(texture),
            _ => None,
        };
        self.content = Content::Image {
            texture: PreviewTexture::load(ctx, frame.pixels, previous),
            status: frame.status,
        };
    }

    pub fn failed(&mut self, error: String) {
        self.content = Content::Failed(error);
    }

    pub fn reset(&mut self) {
        self.content = Content::default();
        self.view = View::default();
        self.notice = None;
        self.zoom_lines = Default::default();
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

    fn pointer_over_image(&mut self, response: &egui::Response) -> bool {
        if response.dragged_by(egui::PointerButton::Primary) {
            self.view.offset += response.drag_delta();
            response.ctx.set_cursor_icon(CursorIcon::Grabbing);
            return false;
        }
        if !response.hovered() {
            return false;
        }
        let hidden = self
            .last_motion
            .is_some_and(|time| time.elapsed() >= CURSOR_HIDE_DELAY);
        response.ctx.set_cursor_icon(if hidden {
            CursorIcon::None
        } else {
            CursorIcon::Grab
        });
        true
    }

    fn input_commands(
        &mut self,
        input: &egui::InputState,
        fullscreen: bool,
        overflow: Option<Vec2>,
        commands: &mut Vec<Command>,
    ) {
        let now = Instant::now();
        let mut point = input.pointer.hover_pos().unwrap_or_default();
        for (index, event) in input.events.iter().enumerate() {
            if crate::ui::copy_requested(input, index) {
                commands.push(Command::Copy);
                continue;
            }
            if let Some(command) = controls::shortcut(event, fullscreen) {
                commands.push(command);
                continue;
            }
            let Some(overflow) = overflow else { continue };
            if let Event::PointerMoved(position) = event {
                point = *position;
            }
            if let Event::PointerButton {
                button,
                pressed: true,
                ..
            } = event
            {
                match button {
                    egui::PointerButton::Extra1 => commands.push(Command::Previous),
                    egui::PointerButton::Extra2 => commands.push(Command::Next),
                    _ => {}
                }
            }
            if let Event::Zoom(factor) = event {
                commands.push(Command::View(Change::Zoom(*factor)));
                continue;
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
            if turns.y != 0. && (modifiers.ctrl || modifiers.command) {
                if self.wheel_buttons
                    && matches!(unit, MouseWheelUnit::Line)
                    && self.zoom_lines.duplicate([point.x, point.y], turns.y, now)
                {
                    continue;
                }
                commands.push(Command::View(Change::Zoom(1.2_f32.powf(turns.y))));
                continue;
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
                    commands.push(if turns.y > 0. {
                        Command::Previous
                    } else {
                        Command::Next
                    });
                }
            }
        }
    }

    fn status(&mut self, ui: &mut Ui, scale: f32) {
        if let Some(notice) = &self.notice {
            let remaining = notice.until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.notice = None;
            } else {
                ui.ctx().request_repaint_after(remaining);
            }
        }
        let text = match (&self.content, &self.notice) {
            (_, Some(notice)) => notice.text.as_str(),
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
                ui.label(zoom_label(scale));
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
        app_settings: &mut crate::Settings,
        blocked: bool,
    ) -> Option<Action> {
        let ctx = ui.ctx().clone();
        self.update_title(&ctx, path, index, count);
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        let bars = self.bars_visible(&ctx, fullscreen);
        let interactive = !blocked && !Popup::is_any_open(&ctx);
        let controls = Controls {
            settings: app_settings,
            selected: None,
            preview: Some(PreviewControls {
                index,
                count,
                playing: self.slideshow.playing(),
                fullscreen,
            }),
        };
        let mut command = if bars {
            window::toolbar(ui, &controls, blocked)
        } else {
            None
        };
        let size = match &self.content {
            Content::Image { texture, .. } => {
                let [w, h] = texture.size();
                Vec2::new(w as f32, h as f32)
            }
            _ => Vec2::ZERO,
        };
        ui.spacing_mut().item_spacing.y = 0.;
        let mut available = ui.available_size();
        if bars {
            available.y = (available.y - BarHeights::PREVIEW.status).max(1.);
        }
        let (rect, response) = ui.allocate_exact_size(available, Sense::click_and_drag());
        if !blocked {
            menu::context(&response, true);
            command = menu::show(ui, &controls).or(command);
        }
        let settings = &mut app_settings.preview;
        let command = command.and_then(controls::from_control);
        let scale = self.view.scale(settings.mode, size, available);
        let mut commands = Vec::new();
        if interactive && command.is_none() && !Popup::is_any_open(&ctx) {
            let hovered = self.pointer_over_image(&response);
            let overflow = hovered.then(|| self.view.size(size) * scale - available);
            ctx.input(|i| self.input_commands(i, fullscreen, overflow, &mut commands));
            if hovered && response.double_clicked() {
                commands.push(Command::View(Change::ToggleSize));
            }
        }
        if commands.is_empty() {
            let waiting = !interactive
                || matches!(self.content, Content::Loading(_))
                || Popup::is_any_open(&ctx);
            commands.extend(command.or_else(|| {
                self.slideshow
                    .advance(&ctx, settings, index, count, waiting)
            }));
        }
        if !commands.is_empty() {
            ctx.request_repaint();
        }
        let mut action = None;
        for command in commands {
            let index = match (&action, &command) {
                (None, _) => index,
                (
                    Some(Action::Navigate(next)),
                    Command::First | Command::Last | Command::Next | Command::Previous,
                ) => *next,
                _ => break,
            };
            match command {
                Command::Scroll(key) => {
                    use egui::Key;
                    let distance = imageviewer_core::layout::preview_scroll_step(
                        available,
                        self.view.size(size) * scale,
                        matches!(key, Key::PageUp | Key::PageDown),
                    );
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
                        let scale = self.view.scale(settings.mode, size, available);
                        self.view.change(change, &mut settings.mode, scale, anchor);
                    }
                }
                Command::Back => action = Some(Action::ClosePreview),
                Command::First => action = Some(Action::Navigate(0)),
                Command::Last => action = Some(Action::Navigate(count - 1)),
                Command::Next if index + 1 < count => action = Some(Action::Navigate(index + 1)),
                Command::Previous if index > 0 => action = Some(Action::Navigate(index - 1)),
                Command::Next => self.notice = Some(Notice::feedback("已经是最后一张")),
                Command::Previous => self.notice = Some(Notice::feedback("已经是第一张")),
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
                    self.notice = Some(Notice::feedback("已复制图片路径"));
                }
                Command::Help => action = Some(Action::Help),
                Command::SetTheme(theme) => action = Some(Action::SetTheme(theme)),
                Command::Loop => settings.looping = !settings.looping,
                Command::Interval(seconds) => settings.seconds = seconds.into(),
                Command::CustomInterval => action = Some(Action::CustomInterval),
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
        match &mut self.content {
            Content::Image { texture, .. } => {
                let bounds = self.view.bounds(rect, self.view.size(size) * scale);
                let mesh = texture.mesh(ui.ctx(), &self.view, bounds, rect);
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
            window::status(ui, true, |ui| self.status(ui, scale));
        }
    }
}
