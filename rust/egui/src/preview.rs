#[cfg(test)]
mod tests;
mod view;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use crate::ui::{menu, window};
use crate::{Action, catalog::name, media::SharedFrame as Frame};
use eframe::egui::{
    self, Align, Context, CursorIcon, Event, Layout, MouseWheelUnit, Popup, Sense, Ui, Vec2,
    ViewportCommand,
};
use imageviewer_core::layout::{BarHeights, CURSOR_HIDE_DELAY, reveal_bars};
use imageviewer_core::view::{PreviewSettings, zoom_label};
use imageviewer_core::viewer::{
    Action as Input, Command, Command::Run, Controls, Notice, PageWheel, PreviewControls,
    preview_shortcut,
};
use view::{Mode, PreviewTexture, TextureCache, View};

type Thumbnail = imageviewer_core::thumbnails::PreviewThumbnail<egui::TextureHandle>;

enum Content {
    Loading {
        hint_at: Instant,
        thumbnail: Option<Thumbnail>,
        previous: Option<(egui::TextureHandle, Arc<egui::Mesh>)>,
    },
    Image {
        texture: PreviewTexture,
        status: String,
        drawn: Option<Arc<egui::Mesh>>,
    },
    Failed(String),
}

impl Default for Content {
    fn default() -> Self {
        Self::Loading {
            hint_at: Instant::now() + Duration::from_millis(200),
            thumbnail: None,
            previous: None,
        }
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
            return Some(Run(Input::Next));
        }
        if !settings.looping {
            *self = Self::Stopped;
            ctx.request_repaint();
        } else if count > 1 {
            return Some(Run(Input::First));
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
    textures: TextureCache,
    view: View,
    slideshow: Slideshow,
    notice: Option<Notice>,
    wheel: PageWheel,
    last_motion: Option<Instant>,
    reveal: bool,
    was_maximized: bool,
}

impl Preview {
    pub fn needs_thumbnail(&self) -> bool {
        matches!(
            self.content,
            Content::Loading {
                thumbnail: None,
                ..
            }
        )
    }

    pub fn show_thumbnail(&mut self, thumb: Thumbnail) {
        if let Content::Loading {
            thumbnail: slot, ..
        } = &mut self.content
        {
            *slot = Some(thumb);
        }
    }

    pub fn loaded(&mut self, ctx: &Context, frame: Frame) {
        let texture = if frame.delay.is_none() {
            self.textures.still(ctx, frame.pixels)
        } else {
            let previous = match &mut self.content {
                Content::Image { texture, .. } => Some(texture),
                _ => None,
            };
            PreviewTexture::load(ctx, frame.pixels, previous)
        };
        self.content = Content::Image {
            texture,
            status: frame.status,
            drawn: None,
        };
    }

    pub fn discard_frame(&mut self) {
        match &mut self.content {
            Content::Loading { previous, .. } => *previous = None,
            Content::Image { drawn, .. } => *drawn = None,
            Content::Failed(_) => {}
        }
    }

    pub fn clear_cache(&mut self) {
        self.discard_frame();
        self.textures = TextureCache::default();
    }

    pub fn failed(&mut self, error: String) {
        self.content = Content::Failed(error);
    }

    pub fn reset(&mut self, navigating: bool) {
        let old = std::mem::take(&mut self.content);
        if navigating
            && let Content::Image {
                texture,
                drawn: Some(mesh),
                ..
            } = old
            && let Some(handle) = texture.into_visible()
            && let Content::Loading { previous, .. } = &mut self.content
        {
            *previous = Some((handle, mesh));
        }
        self.view = View::default();
        self.notice = None;
        self.zoom_lines = Default::default();
        self.wheel.reset_motion();
        if self.slideshow.playing() {
            self.slideshow = Slideshow::Playing { since: None };
        }
    }

    pub fn title(&self, path: &Path, index: usize, count: usize) -> String {
        match &self.content {
            Content::Loading { .. } => format!("正在打开 {}…", name(path)),
            Content::Failed(_) => "加载图片失败".into(),
            Content::Image { texture, .. } => {
                let [w, h] = texture.size();
                format!("Viewer - {} ({w}x{h}) [{}/{count}]", name(path), index + 1)
            }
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
                commands.push(Command::Copy(None));
                continue;
            }
            if let Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } = event
                && let Some(action) = preview_shortcut(
                    &key.name().to_ascii_lowercase(),
                    modifiers.command || modifiers.ctrl,
                    modifiers.shift,
                    modifiers.alt,
                    fullscreen,
                )
            {
                commands.push(Run(action));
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
                    egui::PointerButton::Extra1 => commands.push(Run(Input::Previous)),
                    egui::PointerButton::Extra2 => commands.push(Run(Input::Next)),
                    _ => {}
                }
            }
            if let Event::Zoom(factor) = event {
                commands.push(Run(Input::ZoomAt(*factor, point.into())));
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
                commands.push(Run(Input::ZoomAt(1.2_f32.powf(turns.y), point.into())));
                continue;
            }
            if overflow.max_elem() > 0.5 || !modifiers.is_none() {
                self.wheel.reset_motion();
                let motion = if modifiers.shift || overflow.y <= 0.5 {
                    egui::vec2(turns.x + turns.y, 0.)
                } else {
                    turns
                };
                self.view.pan(motion * 60., overflow);
            } else if let Some(action) = self.wheel.turn(-turns.y * 60., now) {
                commands.push(Run(action));
            }
        }
    }

    fn status(&mut self, ui: &mut Ui, scale: f32, path: &Path) {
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
            (Content::Loading { hint_at, .. }, _) if Instant::now() >= *hint_at => {
                &format!("正在打开 {}…", name(path))
            }
            _ => "",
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

        let scale = self.view.scale(settings.mode, size, available);
        let mut commands = Vec::new();
        if interactive && command.is_none() && !Popup::is_any_open(&ctx) {
            let hovered = self.pointer_over_image(&response);
            let overflow = hovered.then(|| self.view.size(size) * scale - available);
            ctx.input(|i| self.input_commands(i, fullscreen, overflow, &mut commands));
            if hovered && response.double_clicked() {
                commands.push(Run(Input::ToggleFit(
                    response.hover_pos().unwrap_or(rect.center()).into(),
                )));
            }
        }
        if commands.is_empty() {
            let waiting = !interactive
                || matches!(self.content, Content::Loading { .. })
                || Popup::is_any_open(&ctx);
            commands.extend(command.or_else(|| {
                self.slideshow
                    .advance(&ctx, settings, index, count, waiting)
            }));
        }
        let handled = !commands.is_empty();
        let mut action = None;
        for command in commands {
            let index = match (&action, &command) {
                (None, _) => index,
                (
                    Some(Action::Navigate(next)),
                    Run(Input::First | Input::Last | Input::Next | Input::Previous),
                ) => *next,
                _ => break,
            };
            match command {
                Run(Input::ScrollPreview { up, page }) => {
                    let distance = imageviewer_core::layout::preview_scroll_step(
                        available,
                        self.view.size(size) * scale,
                        page,
                    );
                    self.view.offset.y += if up { distance } else { -distance };
                }
                Run(Input::Close) => action = Some(Action::ClosePreview),
                Run(Input::First) => action = Some(Action::Navigate(0)),
                Run(Input::Last) => action = Some(Action::Navigate(count - 1)),
                Run(Input::Next) if index + 1 < count => action = Some(Action::Navigate(index + 1)),
                Run(Input::Previous) if index > 0 => action = Some(Action::Navigate(index - 1)),
                Run(Input::Next) => self.notice = Some(Notice::feedback("已经是最后一张")),
                Run(Input::Previous) => self.notice = Some(Notice::feedback("已经是第一张")),
                Run(Input::Fullscreen) => self.toggle_fullscreen(&ctx, fullscreen),
                Run(Input::Slideshow) => {
                    self.slideshow = if self.slideshow.playing() {
                        Slideshow::Stopped
                    } else {
                        Slideshow::Playing { since: None }
                    }
                }
                Command::Copy(_) => {
                    ctx.copy_text(path.to_string_lossy().into_owned());
                    self.notice = Some(Notice::feedback("已复制图片路径"));
                }
                Run(Input::Help(_)) => action = Some(Action::Help),
                Run(Input::SetTheme(theme)) => action = Some(Action::SetTheme(theme)),
                Run(Input::Loop) => settings.looping = !settings.looping,
                Run(Input::Interval(seconds)) => settings.seconds = seconds.into(),
                Run(Input::CustomInterval) => action = Some(Action::CustomInterval),
                Run(Input::Reveal) => action = Some(Action::Reveal(path.to_owned())),
                Run(Input::Trash) => action = Some(Action::Trash(path.to_owned())),
                Run(input) => {
                    if let Some(change) =
                        input.view_change(matches!(self.content, Content::Image { .. }))
                    {
                        self.wheel.reset_motion();
                        let anchor = match input {
                            Input::ZoomAt(_, p) | Input::ToggleFit(p) => egui::Pos2::from(p),
                            _ => response.hover_pos().unwrap_or(rect.center()),
                        } - rect.center();
                        let scale = self.view.scale(settings.mode, size, available);
                        self.view.change(change, &mut settings.mode, scale, anchor);
                    }
                }
                Command::Label | Command::Show(_) => {}
            }
        }
        if handled && action.is_none() {
            ctx.request_repaint();
        }
        let scale = self.view.scale(settings.mode, size, rect.size());
        self.draw(ui, rect, scale, size, settings.mode);
        if bars {
            window::status(ui, true, |ui| self.status(ui, scale, path));
        }
        action
    }

    fn draw(&mut self, ui: &mut Ui, rect: egui::Rect, scale: f32, size: Vec2, mode: Mode) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0., ui.visuals().panel_fill);
        match &mut self.content {
            Content::Image { texture, drawn, .. } => {
                let bounds = self.view.bounds(rect, self.view.size(size) * scale);
                let mesh = Arc::new(texture.mesh(ui.ctx(), &self.view, bounds, rect));
                *drawn = Some(mesh.clone());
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
            Content::Loading {
                hint_at,
                thumbnail,
                previous,
            } => {
                let wait = hint_at.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    *previous = None;
                } else {
                    ui.ctx().request_repaint_after(wait);
                }
                if let Some(thumb) = thumbnail.as_ref().filter(|_| mode == Mode::Fit) {
                    *previous = None;
                    painter.image(
                        thumb.texture.id(),
                        thumb.bounds(rect),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                } else if let Some((_, mesh)) = previous {
                    painter.add(mesh.clone());
                }
            }
        }
    }
}
