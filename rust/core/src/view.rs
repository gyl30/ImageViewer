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

pub fn zoom_label(scale: f32) -> String {
    format!("{}%", (scale * 100.).round())
}

pub struct View {
    clockwise_uv: [Pos2; 4],
    manual: Option<f32>,
    viewport: Option<Vec2>,
    pub offset: Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self {
            clockwise_uv: [pos2(0., 0.), pos2(1., 0.), pos2(1., 1.), pos2(0., 1.)],
            manual: None,
            viewport: None,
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
            let size = self.size(image);
            match mode {
                // Qt 仅对放不下的图片调用 fitInView，此时每侧留两个逻辑像素。
                Mode::Fit if size.x > area.x || size.y > area.y => {
                    let inner = (area - Vec2::splat(4.)).max(Vec2::splat(1.));
                    (inner / size).min_elem().min(1.)
                }
                Mode::Width => (area.x.max(1.) / size.x).min(1.),
                Mode::Actual | Mode::Fit => 1.,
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
    pub fn pan(&mut self, delta: Vec2, overflow: Vec2) {
        let limit = (overflow * 0.5).max(Vec2::ZERO);
        self.offset = (self.offset + delta).clamp(-limit, limit);
    }

    pub fn bounds(&mut self, area: Rect, size: Vec2) -> Rect {
        let previous = self.viewport.replace(area.size());
        if self.manual.is_none() && previous.is_some_and(|s| s != area.size()) {
            self.offset = Vec2::ZERO;
        }
        self.pan(Vec2::ZERO, size - area.size());
        Rect::from_center_size(area.center() + self.offset, size)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewSettings {
    #[serde(deserialize_with = "preview_mode")]
    pub mode: Mode,
    #[serde(deserialize_with = "slide_seconds")]
    pub seconds: f64,
    pub looping: bool,
}

fn preview_mode<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Mode, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

fn slide_seconds<'de, D: serde::Deserializer<'de>>(input: D) -> Result<f64, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(value
        .as_f64()
        .and_then(interval_seconds)
        .unwrap_or_else(|| PreviewSettings::default().seconds))
}

pub fn interval_seconds(seconds: f64) -> Option<f64> {
    (0.1..=60.)
        .contains(&seconds)
        .then(|| (seconds * 1000.).round() / 1000.)
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            mode: Mode::Fit,
            seconds: 3.,
            looping: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_oversized_images_insets_each_edge_but_width_mode_fills_the_viewport() {
        let view = View::default();
        let area = vec2(1190., 720.);
        let wide = vec2(2000., 300.);
        assert_eq!(view.scale(Mode::Fit, wide, area), 1186. / 2000.);
        assert_eq!(view.scale(Mode::Width, wide, area), 1190. / 2000.);
        assert_eq!(view.scale(Mode::Fit, area, area), 1.);
        assert_eq!(view.scale(Mode::Fit, wide, vec2(1., 1.)), 1. / 2000.);
    }

    #[test]
    fn zoom_labels_round_half_percentages_up() {
        assert_eq!(zoom_label(0.125), "13%");
        assert_eq!(zoom_label(0.625), "63%");
        assert_eq!(zoom_label(1.2), "120%");
    }

    #[test]
    fn invalid_modes_preserve_theme_and_slideshow_settings() {
        for mode in [
            serde_json::json!("Unknown"),
            serde_json::json!(10),
            serde_json::Value::Null,
        ] {
            let json = serde_json::json!({
                "dark": true,
                "preview": { "mode": mode, "seconds": 9, "looping": true },
            });
            let settings: crate::platform::Settings = serde_json::from_value(json).unwrap();
            assert!(matches!(settings.preview.mode, Mode::Fit));
            assert_eq!(settings.dark, Some(true));
            assert_eq!(settings.preview.seconds, 9.);
            assert!(settings.preview.looping);
        }
    }

    #[test]
    fn resize_centers_automatic_views_and_preserves_manual_pan() {
        let mut view = View::default();
        let mut mode = Mode::Actual;
        let image = vec2(2000., 1800.);
        let rect = |w| Rect::from_min_size(Pos2::ZERO, vec2(w, 600.));
        let pan = vec2(80., -120.);
        view.bounds(rect(800.), image);
        view.offset = pan;
        assert_eq!(
            view.bounds(rect(800.), image).center(),
            rect(800.).center() + pan
        );
        assert_eq!(view.bounds(rect(900.), image).center(), rect(900.).center());
        view.change(Change::Zoom(2.), &mut mode, 1., Vec2::ZERO);
        view.offset = pan;
        assert_eq!(
            view.bounds(rect(1000.), image * 2.).center(),
            rect(1000.).center() + pan
        );
    }

    #[test]
    fn invalid_intervals_fall_back_without_losing_other_settings() {
        for seconds in [-1., 0., 0.099, 0.1, 0.5, 1., 1.5, 60., 61.] {
            let json = serde_json::json!({"seconds": seconds, "looping": true});
            let settings: PreviewSettings = serde_json::from_value(json).unwrap();
            assert!(settings.looping);
            assert_eq!(
                settings.seconds,
                if (0.1..=60.).contains(&seconds) {
                    seconds
                } else {
                    3.
                }
            );
        }
    }
}
