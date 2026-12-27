mod region;
pub use region::Region;

use emath::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Fit,
    Actual,
    Width,
}

#[derive(Clone, Copy)]
pub enum Change {
    Mode(Mode),
    ToggleSize,
    Zoom(f32),
    Left,
    Right,
    Horizontal,
    Vertical,
}

pub struct View {
    clockwise_uv: [Pos2; 4],
    manual: Option<f32>,
    pub offset: Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self {
            clockwise_uv: [pos2(0., 0.), pos2(1., 0.), pos2(1., 1.), pos2(0., 1.)],
            manual: None,
            offset: Vec2::ZERO,
        }
    }
}

impl View {
    pub fn size(&self, original: Vec2) -> Vec2 {
        if self.clockwise_uv[0].x == self.clockwise_uv[1].x {
            vec2(original.y, original.x)
        } else {
            original
        }
    }

    pub fn scale(&self, mode: Mode, image: Vec2, area: Vec2) -> f32 {
        self.manual.unwrap_or_else(|| {
            let fit = area.max(Vec2::splat(1.)) / self.size(image);
            match mode {
                Mode::Fit => fit.min_elem().min(1.),
                Mode::Width => fit.x.min(1.),
                Mode::Actual => 1.,
            }
        })
    }

    pub fn change(&mut self, change: Change, mode: &mut Mode, scale: f32, anchor: Vec2) {
        match change {
            Change::Mode(next) => {
                *mode = next;
                self.manual = None;
            }
            Change::ToggleSize => {
                if self.manual.take().is_none() {
                    if scale < 1. {
                        self.manual = Some(1.);
                        self.offset = anchor + (self.offset - anchor) / scale;
                        return;
                    }
                    *mode = Mode::Fit;
                }
            }
            Change::Zoom(factor) => {
                let target = (scale * factor).clamp(scale.min(0.05), scale.max(32.));
                self.manual = Some(target);
                self.offset = anchor + (self.offset - anchor) * (target / scale);
                return;
            }
            Change::Left => self.clockwise_uv.rotate_left(1),
            Change::Right => self.clockwise_uv.rotate_right(1),
            Change::Horizontal => {
                self.clockwise_uv.swap(0, 1);
                self.clockwise_uv.swap(2, 3);
            }
            Change::Vertical => self.clockwise_uv.reverse(),
        }
        self.offset = Vec2::ZERO;
    }

    pub fn uv(&self) -> [Pos2; 4] {
        self.clockwise_uv
    }
    pub fn bounds(&mut self, area: Rect, size: Vec2) -> Rect {
        let limit = ((size - area.size()) * 0.5).max(Vec2::ZERO);
        self.offset = self.offset.clamp(-limit, limit);
        Rect::from_center_size(area.center() + self.offset, size)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewSettings {
    pub mode: Mode,
    pub seconds: u32,
    pub looping: bool,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            mode: Mode::Fit,
            seconds: 3,
            looping: false,
        }
    }
}
