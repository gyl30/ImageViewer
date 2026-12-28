use std::{
    cell::Cell,
    collections::HashMap,
    time::{Duration, Instant},
};

use bytes::Bytes;
use iced::{
    Element, Event, Fill, Point, Rectangle, Renderer, Size, Theme, alignment, keyboard, mouse,
    widget::{canvas, image::Handle, pin, space, stack, text, tooltip},
    window,
};
use imageviewer_core::{
    layout::{CURSOR_HIDE_DELAY, SCROLLBAR},
    viewer::{Action, Card, GalleryDrag, GalleryScroll, Picture},
};

use crate::Message;
use iced_runtime::image::Allocation;

fn texture(picture: &Picture) -> Handle {
    let (w, h) = picture.pixels.dimensions();
    Handle::from_rgba(w, h, Bytes::from_owner(picture.clone()))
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
    pub auto_hide_cursor: bool,
    pub wheel_buttons: bool,
    pub scroll: Option<GalleryScroll>,
    pub pointer: Cell<Option<[f32; 2]>>,
    preview: bool,
    cards: Vec<Card>,
    textures: HashMap<u64, Handle>,
    recent: Vec<(Picture, Allocation)>,
    requested: Option<u64>,
}

impl Surface {
    pub fn new(preview: bool) -> Self {
        Self {
            preview,
            auto_hide_cursor: false,
            wheel_buttons: false,
            scroll: None,
            pointer: Cell::default(),
            cards: Vec::new(),
            textures: HashMap::new(),
            recent: Vec::new(),
            requested: None,
        }
    }

    pub fn replace(&mut self, cards: impl IntoIterator<Item = Card>) {
        self.cards.clear();
        self.cards.extend(cards);
        self.textures = self
            .cards
            .iter()
            .filter_map(|card| card.image.as_ref())
            .map(|image| {
                let handle = self
                    .textures
                    .remove(&image.id)
                    .or_else(|| {
                        self.recent
                            .iter()
                            .find(|(previous, _)| {
                                std::sync::Arc::ptr_eq(&previous.pixels, &image.pixels)
                            })
                            .map(|(_, a)| a.handle().clone())
                    })
                    .unwrap_or_else(|| texture(image));
                (image.id, handle)
            })
            .collect();
    }

    fn current(&self) -> Option<&Picture> {
        self.cards.first()?.image.as_ref()
    }

    pub fn clear_previews(&mut self) {
        self.recent.clear();
        self.requested = None;
    }

    pub fn allocate_preview(&mut self) -> iced::Task<Message> {
        let Some(picture) = self.current() else {
            return iced::Task::none();
        };
        if !picture.still || picture.pixels.len() > (64 << 20) || self.requested == Some(picture.id)
        {
            return iced::Task::none();
        }
        let id = picture.id;
        self.requested = Some(id);
        let handle = &self.textures[&id];
        if self
            .recent
            .iter()
            .any(|(_, a)| a.handle().id() == handle.id())
        {
            return iced::Task::none();
        }
        iced_runtime::image::allocate(handle.clone())
            .map(move |result| Message::Allocated(id, result.ok()))
    }

    pub fn retain_preview(&mut self, id: u64, allocation: Allocation) {
        if self.requested == Some(id)
            && let Some(picture) = self.current().filter(|p| p.id == id).cloned()
        {
            if self.recent.len() == 2 {
                self.recent.remove(0);
            }
            self.recent.push((picture, allocation));
        }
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
