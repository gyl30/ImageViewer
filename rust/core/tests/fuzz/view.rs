use emath::{Rect, pos2, vec2};
use imageviewer_core::view::{Change, Mode, View};
use proptest::prelude::*;

#[derive(Clone, Copy, Debug)]
enum Transform {
    Left,
    Right,
    Horizontal,
    Vertical,
}

fn transforms() -> impl Strategy<Value = Transform> {
    use Transform::*;
    prop::sample::select(vec![Left, Right, Horizontal, Vertical])
}

fn origin(start: f32, available: f32, size: f32) -> f32 {
    if size < available {
        (available - size) / 2.
    } else {
        start.clamp(available - size, 0.)
    }
}

proptest! {
    #[test]
    fn rotations_and_reflections_follow_screen_axes(
        (w, h) in (1u16..=8192, 1u16..=8192),
        (width, height) in (320u16..=3840, 240u16..=2160),
        steps in prop::collection::vec(transforms(), 1..=64),
    ) {
        let mut view = View::default();
        let mut mode = Mode::Fit;
        let image = vec2(w.into(), h.into());
        let area = vec2(width.into(), height.into());
        let corners = [pos2(0., 0.), pos2(1., 0.), pos2(1., 1.), pos2(0., 1.)];
        let mut projected = corners;
        let mut size = image;

        for step in steps {
            let action = match step {
                Transform::Left => Change::Left,
                Transform::Right => Change::Right,
                Transform::Horizontal => Change::Horizontal,
                Transform::Vertical => Change::Vertical,
            };
            let scale = view.scale(mode, image, area);
            view.change(action, &mut mode, scale, vec2(0., 0.));

            // 从原图向屏幕投影四角，检查渲染时反向采样得到的纹理坐标。
            projected = projected.map(|p| match step {
                Transform::Left => pos2(p.y, 1. - p.x),
                Transform::Right => pos2(1. - p.y, p.x),
                Transform::Horizontal => pos2(1. - p.x, p.y),
                Transform::Vertical => pos2(p.x, 1. - p.y),
            });
            for (screen, source) in corners.into_iter().zip(view.uv()) {
                let index = projected.iter().position(|&p| p == screen).unwrap();
                prop_assert_eq!(source, corners[index]);
            }
            if matches!(step, Transform::Left | Transform::Right) {
                size = vec2(size.y, size.x);
            }
            prop_assert_eq!(view.size(image), size);
            let scale = view.scale(mode, image, area);
            let fit = size * scale;
            prop_assert!(scale > 0. && scale <= 1.);
            prop_assert!(fit.x <= area.x + 0.001 && fit.y <= area.y + 0.001);
            if size.x <= area.x && size.y <= area.y {
                prop_assert_eq!(scale, 1.);
            } else {
                prop_assert!(((area - fit).min_elem() - 4.).abs() < 0.001);
            }
        }
    }

    #[test]
    fn zoom_keeps_cursor_anchor_and_drag_respects_image_edges(
        (w, h) in (1u16..=8192, 1u16..=8192),
        (width, height) in (320u16..=3840, 240u16..=2160),
        steps in prop::collection::vec(
            (any::<bool>(), 0u8..=100, 0u8..=100, -2048i16..=2048, -2048i16..=2048),
            1..=48,
        ),
    ) {
        let mut view = View::default();
        let mut mode = Mode::Actual;
        let image = vec2(w.into(), h.into());
        let area = Rect::from_min_size(pos2(10., 32.), vec2(width.into(), height.into()));
        let mut rect = view.bounds(area, image);
        for (zoom_in, x, y, dx, dy) in steps {
            let factor = if zoom_in { 1.2 } else { 1. / 1.2 };
            let pointer = area.size() * vec2(x.into(), y.into()) * 0.01;
            let scale = view.scale(mode, image, area.size());
            let target = (scale * factor).clamp(0.05, 32.);
            let drag = vec2(dx.into(), dy.into());
            let fixed = area.min + pointer;
            let local = (fixed - rect.min) / scale;
            let start = pointer - local * target + drag;

            view.change(Change::Zoom(factor), &mut mode, scale, fixed - area.center());
            view.offset += drag;
            let actual = view.scale(mode, image, area.size());
            prop_assert_eq!(actual, target);
            rect = view.bounds(area, view.size(image) * actual);
            let size = image * target;
            let expected = area.min + vec2(
                origin(start.x, area.width(), size.x),
                origin(start.y, area.height(), size.y),
            );
            prop_assert!(rect.min.distance(expected) < 0.125);
            prop_assert!(rect.max.distance(expected + size) < 0.125);
        }
    }
}
