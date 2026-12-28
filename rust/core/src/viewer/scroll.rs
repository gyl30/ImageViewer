use super::{Action, Viewer};
use std::time::{Duration, Instant};

/// 翻图每格为 60 像素，正方向向后。切图只清除未满一格的位移，保留去抖时间。
#[derive(Default, Clone, Copy)]
pub struct PageWheel {
    remainder: f32,
    motion: Option<Instant>,
    last_turn: Option<(Instant, bool)>,
}

impl PageWheel {
    pub fn reset_motion(&mut self) {
        self.remainder = 0.;
    }

    pub fn turn(&mut self, dy: f32, now: Instant) -> Option<Action> {
        if !dy.is_finite() || dy == 0. {
            return None;
        }
        let forward = dy > 0.;
        if self.remainder.signum() != dy.signum()
            || self
                .motion
                .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(400))
        {
            self.reset_motion();
        }
        if self.last_turn.is_some_and(|(t, direction)| {
            direction == forward && now.duration_since(t) < Duration::from_millis(150)
        }) {
            return None;
        }
        self.motion = Some(now);
        self.remainder += dy;
        if self.remainder.abs() < 60. {
            return None;
        }
        self.reset_motion();
        self.last_turn = Some((now, forward));
        Some(if forward {
            Action::Next
        } else {
            Action::Previous
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GalleryScroll {
    pub top: f32,
    pub length: f32,
    offset: f32,
    page: f32,
    maximum: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct GalleryDrag {
    origin: f32,
    offset: f32,
    scale: f32,
}

impl Viewer {
    pub fn gallery_scroll(&self) -> Option<GalleryScroll> {
        let page = self.viewport.height();
        let maximum = self.layout.height - page;
        if maximum <= 0. || page <= 1. {
            return None;
        }
        let length = (page * page / self.layout.height).clamp(24_f32.min(page * 0.5), page - 0.5);
        let offset = self.viewport.top();
        Some(GalleryScroll {
            top: offset / maximum * (page - length),
            length,
            offset,
            page,
            maximum,
        })
    }
}

impl GalleryScroll {
    pub fn press(self, y: f32) -> (Option<GalleryDrag>, Option<Action>) {
        if y < self.top {
            return (None, Some(Action::Scroll(-self.page)));
        }
        if y > self.top + self.length {
            return (None, Some(Action::Scroll(self.page)));
        }
        let drag = GalleryDrag {
            origin: y,
            offset: self.offset,
            scale: self.maximum / (self.page - self.length),
        };
        (Some(drag), None)
    }

    pub fn pan(self, y: f32) -> GalleryDrag {
        GalleryDrag {
            origin: y,
            offset: self.offset,
            scale: -1.,
        }
    }
}

impl GalleryDrag {
    pub fn action(self, y: f32) -> Action {
        Action::ScrollTo(self.offset + (y - self.origin) * self.scale)
    }
}
