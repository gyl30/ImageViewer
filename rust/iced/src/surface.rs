use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use bytes::Bytes;
use iced::{
    Event, Point, Rectangle, Renderer, Theme, keyboard, mouse,
    widget::{canvas, image::Handle},
    window,
};
use imageviewer_core::{
    layout::CURSOR_HIDE_DELAY,
    viewer::{Action, Card, Picture},
};

use crate::Message;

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
    pub x11: bool,
    preview: bool,
    cards: Vec<Card>,
    textures: HashMap<u64, Handle>,
}

impl Surface {
    pub fn new(preview: bool) -> Self {
        Self {
            preview,
            auto_hide_cursor: false,
            x11: false,
            cards: Vec::new(),
            textures: HashMap::new(),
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
                    .unwrap_or_else(|| texture(image));
                (image.id, handle)
            })
            .collect();
    }

    pub fn empty(&self) -> bool {
        self.cards.is_empty()
    }

    fn hit(&self, point: Point) -> Option<usize> {
        self.cards
            .iter()
            .find(|card| rect(card).contains(point))
            .map(|card| card.index)
    }
}

#[derive(Default)]
pub struct Input {
    hide_at: Option<Instant>,
    last_click: Option<(Point, Instant)>,
    drag: Option<Point>,
    modifiers: keyboard::Modifiers,
    last_zoom_line: Option<(Point, f32, Instant)>,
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
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                if state.modifiers != *modifiers {
                    state.modifiers = *modifiers;
                    state.last_zoom_line = None;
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
                let delta = *position - state.drag.replace(*position)?;
                Action::Pan(delta.x, delta.y)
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
                    let point = cursor.position_in(bounds)?;
                    let double = state.last_click.take().is_some_and(|(prev, t)| {
                        prev.distance(point) < 6. && t.elapsed() <= Duration::from_millis(350)
                    });
                    if !double {
                        state.last_click = Some((point, Instant::now()));
                    }
                    match (self.preview, double) {
                        (true, true) => Action::ToggleFit([point.x, point.y]),
                        (true, false) => {
                            state.drag = cursor.position();
                            return Some(canvas::Action::capture());
                        }
                        (false, true) => Action::Preview(self.hit(point)?),
                        (false, false) => Action::Select(self.hit(point)),
                    }
                }
                Mouse::WheelScrolled { delta } => {
                    let down = match delta {
                        ScrollDelta::Lines { y, .. } => -y * 60.,
                        ScrollDelta::Pixels { y, .. } => -y,
                    };
                    if down == 0. {
                        return None;
                    }
                    if !self.preview {
                        Action::Scroll(down)
                    } else if state.modifiers.command() || state.modifiers.control() {
                        let point = cursor.position_in(bounds)?;
                        let previous = state.last_zoom_line.take();
                        if self.x11
                            && matches!(delta, ScrollDelta::Lines { y, .. } if y.abs() == 1.)
                        {
                            if previous.is_some_and(|(p, d, t)| {
                                p == point && d == down && t.elapsed() < Duration::from_millis(2)
                            }) {
                                return Some(canvas::Action::capture());
                            }
                            state.last_zoom_line = Some((point, down, Instant::now()));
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
            }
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
