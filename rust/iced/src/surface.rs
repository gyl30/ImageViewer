use std::{
    cell::Cell,
    collections::HashMap,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use bytes::Bytes;
use iced::{
    Element, Event, Fill, Point, Rectangle, Renderer, Size, Theme, alignment, keyboard, mouse,
    widget::{canvas, image::Handle, pin, space, stack, text, tooltip},
    window,
};
use iced_runtime::core::image::Renderer as _;
use image::RgbaImage;
use imageviewer_core::{
    layout::{CURSOR_HIDE_DELAY, SCROLLBAR},
    viewer::{Action, Card, GalleryDrag, GalleryScroll, Picture},
};

use crate::Message;

fn texture_size(picture: &Picture, card: &Card, preview: bool, scale: f32) -> (u32, u32) {
    // iced_wgpu 用 2048² 的图集分层上传。
    const EDGE: u32 = 2048;
    let (w, h) = picture.pixels.dimensions();
    let longest = w.max(h);
    if preview
        && picture.still
        && longest > EDGE
        && card.w.max(card.h) * scale.max(1.) <= EDGE as f32
    {
        let fit = |n: u32| (n * EDGE).div_ceil(longest);
        return (fit(w), fit(h));
    }
    (w, h)
}

fn matches_size(handle: &Handle, size: (u32, u32)) -> bool {
    matches!(handle, Handle::Rgba { width, height, .. } if (*width, *height) == size)
}

fn texture(picture: &Picture, (w, h): (u32, u32)) -> Handle {
    if (w, h) != picture.pixels.dimensions() {
        let scaled = image::imageops::thumbnail(&*picture.pixels, w, h);
        return Handle::from_rgba(w, h, scaled.into_raw());
    }
    Handle::from_rgba(w, h, Bytes::from_owner(picture.clone()))
}

fn preview_texture(
    recent: &mut Vec<(Weak<RgbaImage>, Handle)>,
    picture: &Picture,
    size: (u32, u32),
) -> Handle {
    let source = Arc::downgrade(&picture.pixels);
    let handle = recent
        .iter()
        .position(|(previous, handle)| previous.ptr_eq(&source) && matches_size(handle, size))
        .map(|index| recent.remove(index).1)
        .unwrap_or_else(|| texture(picture, size));
    if recent.len() == 2 {
        recent.remove(0);
    }
    recent.push((source, handle.clone()));
    handle
}

fn align_thin_edges(card: &mut Card, scale: f32) {
    for (start, length) in [(&mut card.x, &mut card.w), (&mut card.y, &mut card.h)] {
        if *length * scale <= 1. {
            let center = *start + *length * 0.5;
            *start = (center * scale).floor() / scale;
            *length = 1. / scale;
        }
    }
}

fn rect(card: &Card) -> Rectangle {
    Rectangle {
        x: card.x,
        y: card.y,
        width: card.w,
        height: card.h,
    }
}

pub struct Surface {
    pub scale: f32,
    pub auto_hide_cursor: bool,
    pub wheel_buttons: bool,
    pub scroll: Option<GalleryScroll>,
    pub pointer: Cell<Option<[f32; 2]>>,
    preview: bool,
    cards: Vec<Card>,
    textures: HashMap<u64, Handle>,
    recent: Vec<(Weak<RgbaImage>, Handle)>,
}

impl Surface {
    pub fn new(preview: bool) -> Self {
        Self {
            preview,
            scale: 1.,
            auto_hide_cursor: false,
            wheel_buttons: false,
            scroll: None,
            pointer: Cell::default(),
            cards: Vec::new(),
            textures: HashMap::new(),
            recent: Vec::new(),
        }
    }

    pub fn replace(&mut self, cards: impl IntoIterator<Item = Card>) {
        self.cards.clear();
        self.cards.extend(cards);
        if self.preview {
            self.recent.retain(|(source, _)| source.strong_count() > 0);
            for card in &mut self.cards {
                align_thin_edges(card, self.scale);
            }
        }
        self.textures = self
            .cards
            .iter()
            .filter_map(|card| {
                let image = card.image.as_ref()?;
                let size = texture_size(image, card, self.preview, self.scale);
                let handle = self
                    .textures
                    .remove(&image.id)
                    .filter(|handle| matches_size(handle, size))
                    .unwrap_or_else(|| {
                        if self.preview && image.still && image.pixels.len() <= (64 << 20) {
                            preview_texture(&mut self.recent, image, size)
                        } else {
                            texture(image, size)
                        }
                    });
                Some((image.id, handle))
            })
            .collect();
    }

    pub fn clear_previews(&mut self) {
        self.recent.clear();
    }

    pub fn view(&self, empty: impl FnOnce() -> Element<'static, Message>) -> Element<'_, Message> {
        let mut layers = stack![canvas(self).width(Fill).height(Fill)];
        if self.cards.is_empty() {
            layers = layers.push(empty());
        } else if !self.preview {
            for card in &self.cards {
                let top = card.y.max(0.);
                let height = card.y + card.h - top;
                if height <= 0. {
                    continue;
                }
                let tip = tooltip(
                    space().width(card.w).height(height),
                    text(card.path.as_str())
                        .size(13)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    tooltip::Position::FollowCursor,
                )
                .delay(Duration::from_millis(500))
                .style(crate::style::panel)
                .gap(6);
                layers = layers.push(pin(tip).x(card.x).y(top));
            }
        }
        layers.into()
    }

    fn press(&self, state: &mut Input, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action> {
        let point = cursor.position_in(bounds)?;
        let hit = self.hit(point);
        if !self.preview && hit.is_none() {
            state.last_click = None;
            if let Some(scroll) = self.scroll {
                if point.x >= bounds.width - SCROLLBAR {
                    let (drag, action) = scroll.press(point.y);
                    state.drag = drag.map(Drag::Gallery);
                    return action;
                }
                state.drag = Some(Drag::Gallery(scroll.pan(point.y)));
            }
            return Some(Action::Select(None));
        }
        let double = state.last_click.take().is_some_and(|(prev, t)| {
            prev.distance(point) < 6. && t.elapsed() <= Duration::from_millis(350)
        });
        if !double {
            state.last_click = Some((point, Instant::now()));
        }
        match (self.preview, double) {
            (true, true) => Some(Action::ToggleFit([point.x, point.y])),
            (true, false) => {
                state.drag = cursor.position().map(Drag::Preview);
                None
            }
            (false, true) => hit.map(Action::Preview),
            (false, false) => Some(Action::Select(hit)),
        }
    }

    fn hit(&self, point: Point) -> Option<usize> {
        self.cards
            .iter()
            .find(|card| rect(card).contains(point))
            .map(|card| card.index)
    }
}

enum Drag {
    Preview(Point),
    Gallery(GalleryDrag),
}

#[derive(Default)]
pub struct Input {
    contacts: crate::pinch::Contacts,
    hide_at: Option<Instant>,
    last_click: Option<(Point, Instant)>,
    drag: Option<Drag>,
    modifiers: keyboard::Modifiers,
    zoom_lines: imageviewer_core::platform::X11Wheel,
}

impl canvas::Program<Message> for Surface {
    type State = Input;

    fn update(
        &self,
        state: &mut Input,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use mouse::{Button, Event as Mouse, ScrollDelta};

        if self.preview {
            self.pointer
                .set(cursor.position_in(bounds).map(|p| [p.x, p.y]));
        }
        if !self.auto_hide_cursor {
            state.hide_at = None;
        } else if state.drag.is_none() {
            match event {
                Event::Mouse(Mouse::CursorMoved { .. }) => {
                    state.hide_at = Some(Instant::now() + CURSOR_HIDE_DELAY);
                }
                Event::Window(window::Event::RedrawRequested(now)) => {
                    let at = *state.hide_at.get_or_insert(*now + CURSOR_HIDE_DELAY);
                    return (at > *now).then(|| canvas::Action::request_redraw_at(at));
                }
                _ => {}
            }
        }
        let action = match event {
            Event::Touch(event) if self.preview => state.contacts.update(*event, bounds)?,
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                if state.modifiers != *modifiers {
                    state.modifiers = *modifiers;
                    state.zoom_lines = Default::default();
                }
                return None;
            }
            Event::Window(window::Event::Unfocused) => {
                *state = Input::default();
                return None;
            }
            Event::Mouse(Mouse::ButtonReleased(Button::Left)) => {
                state.drag = None;
                return None;
            }
            Event::Mouse(Mouse::CursorMoved { position }) if state.drag.is_some() => {
                match state.drag.as_mut()? {
                    Drag::Preview(last) => {
                        let delta = *position - *last;
                        *last = *position;
                        Action::Pan(delta.x, delta.y)
                    }
                    Drag::Gallery(drag) => drag.action(position.y - bounds.y),
                }
            }
            Event::Mouse(event) if cursor.is_over(bounds) => match event {
                Mouse::ButtonPressed(Button::Right) => {
                    return Some(
                        canvas::Action::publish(Message::Context {
                            preview: self.preview,
                            index: self.hit(cursor.position_in(bounds)?),
                            position: cursor.position()?,
                        })
                        .and_capture(),
                    );
                }
                Mouse::ButtonPressed(Button::Back) if self.preview => Action::Previous,
                Mouse::ButtonPressed(Button::Forward) if self.preview => Action::Next,
                Mouse::ButtonPressed(Button::Left) => {
                    let Some(action) = self.press(state, bounds, cursor) else {
                        return Some(canvas::Action::capture());
                    };
                    action
                }
                Mouse::WheelScrolled { delta } => {
                    let (dx, down) = match delta {
                        ScrollDelta::Lines { x, y } => (x * 60., -y * 60.),
                        ScrollDelta::Pixels { x, y } => (*x, -y),
                    };
                    if down == 0. {
                        if !self.preview || dx == 0. {
                            return None;
                        }
                        Action::Pan(dx, 0.)
                    } else if !self.preview {
                        Action::Scroll(down)
                    } else if state.modifiers.command() || state.modifiers.control() {
                        let point = cursor.position_in(bounds)?;
                        if self.wheel_buttons
                            && let ScrollDelta::Lines { y, .. } = delta
                            && state
                                .zoom_lines
                                .duplicate([point.x, point.y], *y, Instant::now())
                        {
                            return Some(canvas::Action::capture());
                        }
                        Action::ZoomAt(1.2_f32.powf(-down / 60.), [point.x, point.y])
                    } else if state.modifiers.shift() {
                        Action::Pan(-down, 0.)
                    } else if !state.modifiers.is_empty() {
                        Action::Pan(0., -down)
                    } else {
                        Action::Wheel(down)
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(canvas::Action::publish(Message::Action(action)).and_capture())
    }

    fn draw(
        &self,
        _: &Input,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        // Iced 0.14 的全局 allocate 只作用于首个窗口（图库）。在预览自身的
        // 渲染器上访问近期纹理，让 wgpu 和 tiny-skia 在帧末回收时保留它们。
        for (_, handle) in &self.recent {
            let _ = renderer.measure_image(handle);
        }
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let palette = crate::style::palette(theme);
        frame.fill_rectangle(
            Point::ORIGIN,
            bounds.size(),
            crate::style::color(palette.surface),
        );
        for card in &self.cards {
            let area = rect(card);
            if !self.preview && card.selected {
                let outline = area.expand(3.);
                frame.fill_rectangle(
                    outline.position(),
                    outline.size(),
                    crate::style::color(palette.accent),
                );
            }
            if let Some(image) = &card.image {
                frame.draw_image(area, &self.textures[&image.id]);
            } else {
                frame.fill_rectangle(
                    area.position(),
                    area.size(),
                    crate::style::color(palette.raised),
                );
                if card.w >= 80. && card.h >= 32. {
                    frame.fill_text(canvas::Text {
                        content: card.placeholder.into(),
                        position: area.center(),
                        size: 12.into(),
                        align_x: text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        color: crate::style::color(palette.text),
                        ..Default::default()
                    });
                }
            }
        }
        if let Some(scroll) = self.scroll {
            frame.fill_rectangle(
                Point::new(bounds.width - SCROLLBAR, scroll.top),
                Size::new(SCROLLBAR, scroll.length),
                crate::style::color(palette.scrollbar),
            );
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Input,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) && state.hide_at.is_some_and(|at| Instant::now() >= at) {
            mouse::Interaction::Hidden
        } else if cursor
            .position_in(bounds)
            .and_then(|p| self.hit(p))
            .is_some()
        {
            if self.preview {
                mouse::Interaction::Grab
            } else {
                mouse::Interaction::Pointer
            }
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_runtime::core::image::Id;

    fn show(surface: &mut Surface, id: u64, pixels: &Arc<RgbaImage>, still: bool) -> Id {
        surface.replace([Card {
            index: 0,
            x: 0.,
            y: 0.,
            w: 1.,
            h: 1.,
            selected: false,
            name: String::new(),
            path: String::new(),
            placeholder: "",
            image: Some(Picture {
                id,
                pixels: pixels.clone(),
                still,
            }),
        }]);
        surface.textures[&id].id()
    }

    #[test]
    fn zoom_and_dpi_choose_and_reuse_the_matching_texture() {
        let mut surface = Surface::new(true);
        let pixels = Arc::new(RgbaImage::new(4096, 8));
        let reduced = show(&mut surface, 1, &pixels, true);
        assert!(matches_size(&surface.textures[&1], (2048, 4)));
        let mut card = surface.cards[0].clone();
        card.w = 1024.;
        surface.scale = 2.;
        surface.replace([card.clone()]);
        assert_eq!(surface.textures[&1].id(), reduced);
        card.w += 1.;
        surface.replace([card.clone()]);
        let original = surface.textures[&1].id();
        assert_ne!(original, reduced);
        assert!(matches_size(&surface.textures[&1], pixels.dimensions()));
        surface.scale = 1.;
        surface.replace([card.clone()]);
        assert_eq!(surface.textures[&1].id(), reduced);
        card.w = 4096.;
        surface.replace([card]);
        assert_eq!(surface.textures[&1].id(), original);
        assert_eq!(show(&mut surface, 2, &pixels, true), reduced);
    }

    #[test]
    fn thin_previews_cover_a_physical_pixel_in_both_orientations() {
        let mut surface = Surface::new(true);
        show(&mut surface, 1, &Arc::new(RgbaImage::new(1, 512)), true);
        let mut card = surface.cards[0].clone();
        for scale in [1., 1.5, 2.] {
            surface.scale = scale;
            for edge in [0.1, 1.] {
                for (w, h) in [(edge, 512.), (512., edge)] {
                    card.x = 31.5 / scale;
                    card.y = 31.5 / scale;
                    card.w = w / scale;
                    card.h = h / scale;
                    surface.replace([card.clone()]);
                    let drawn = &surface.cards[0];
                    let snap = |n: f32| (n * scale).round_ties_even();
                    assert!(snap(drawn.x + drawn.w) > snap(drawn.x));
                    assert!(snap(drawn.y + drawn.h) > snap(drawn.y));
                }
            }
        }
    }

    #[test]
    fn thin_stills_keep_one_pixel_and_only_preview_stills_are_reduced() {
        let pixels = Arc::new(RgbaImage::new(1, 8192));
        for (preview, still, height) in
            [(true, true, 2048), (false, true, 8192), (true, false, 8192)]
        {
            let mut surface = Surface::new(preview);
            show(&mut surface, 1, &pixels, still);
            assert!(matches_size(&surface.textures[&1], (1, height)));
        }
    }

    #[test]
    fn revisiting_a_still_reuses_its_texture_until_eviction_or_clear() {
        let mut surface = Surface::new(true);
        let a = Arc::new(RgbaImage::new(1, 1));
        let b = Arc::new(RgbaImage::new(1, 1));
        let c = Arc::new(RgbaImage::new(1, 1));
        let first = show(&mut surface, 1, &a, true);
        let second = show(&mut surface, 2, &b, true);
        assert_ne!(first, second);
        surface.replace(None);
        assert_eq!(show(&mut surface, 3, &a, true), first);
        show(&mut surface, 4, &c, true);
        assert_eq!(show(&mut surface, 5, &a, true), first);
        assert_ne!(show(&mut surface, 6, &b, true), second);
        let retained = Arc::downgrade(&a);
        drop(a);
        assert!(retained.upgrade().is_some());
        surface.clear_previews();
        assert!(retained.upgrade().is_none());
    }

    #[test]
    fn reduced_previews_do_not_keep_evicted_originals_alive() {
        let mut surface = Surface::new(true);
        let pixels = Arc::new(RgbaImage::new(4096, 8));
        let original = Arc::downgrade(&pixels);
        let reduced = show(&mut surface, 1, &pixels, true);
        surface.replace(None);
        assert_eq!(show(&mut surface, 2, &pixels, true), reduced);
        drop(pixels);
        surface.replace(None);
        assert!(original.upgrade().is_none());
    }

    #[test]
    fn animation_frames_do_not_displace_stills() {
        let mut surface = Surface::new(true);
        let a = Arc::new(RgbaImage::new(1, 1));
        let b = Arc::new(RgbaImage::new(1, 1));
        let c = Arc::new(RgbaImage::new(1, 1));
        let first = show(&mut surface, 1, &a, true);
        show(&mut surface, 2, &b, true);
        let frame = show(&mut surface, 3, &c, false);
        assert_ne!(show(&mut surface, 4, &c, false), frame);
        assert_eq!(show(&mut surface, 5, &a, true), first);
    }
}
