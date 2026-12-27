use iced::{Point, Rectangle, touch};
use imageviewer_core::viewer::Action;

#[derive(Default)]
pub struct Contacts(Vec<(touch::Finger, Point)>);

impl Contacts {
    pub fn update(&mut self, event: touch::Event, bounds: Rectangle) -> Option<Action> {
        use touch::Event::*;
        match event {
            FingerPressed { id, position } if bounds.contains(position) => {
                if self.0.len() < 2 && !self.0.iter().any(|(finger, _)| *finger == id) {
                    self.0.push((id, position));
                }
            }
            FingerLifted { id, .. } | FingerLost { id, .. } => {
                self.0.retain(|(finger, _)| *finger != id);
            }
            FingerMoved { id, position } => {
                let index = self.0.iter().position(|(finger, _)| *finger == id)?;
                let previous = std::mem::replace(&mut self.0[index].1, position);
                let other = self.0.get(1 - index)?.1;
                let before = previous.distance(other);
                let after = position.distance(other);
                if before >= 1. && after >= 1. && before != after {
                    let center = other + (position - other) * 0.5;
                    return Some(Action::ZoomAt(
                        after / before,
                        [center.x - bounds.x, center.y - bounds.y],
                    ));
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use touch::{Event::*, Finger};

    #[test]
    fn touch_zoom_uses_canvas_coordinates_and_forgets_lost_contacts() {
        let mut contacts = Contacts::default();
        let bounds = Rectangle::new(Point::new(10., 48.), iced::Size::new(320., 200.));
        let mut send = |event| contacts.update(event, bounds);
        let first = Finger(5);
        let second = Finger(19);
        send(FingerPressed {
            id: first,
            position: Point::new(50., 88.),
        });
        send(FingerPressed {
            id: second,
            position: Point::new(150., 88.),
        });
        let moved = |x| FingerMoved {
            id: second,
            position: Point::new(x, 88.),
        };
        assert_eq!(send(moved(250.)), Some(Action::ZoomAt(2., [140., 40.])));
        assert_eq!(send(moved(150.)), Some(Action::ZoomAt(0.5, [90., 40.])));
        send(FingerLost {
            id: first,
            position: Point::new(50., 88.),
        });
        assert_eq!(send(moved(200.)), None);
    }
}
