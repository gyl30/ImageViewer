use gpui::{
    Background, CursorStyle, MouseButton, Pixels, ResizeEdge, Size, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, rgb,
};
use imageviewer_core::theme::Theme;

pub fn available(window: &Window, custom: bool, theme: Theme) -> f32 {
    let reserved = if !custom {
        0.
    } else {
        match theme {
            Theme::Mac => 66.,
            Theme::Xp => 88.,
            _ => 112.,
        }
    };
    (f32::from(window.viewport_size().width) - reserved - 14.).max(0.)
}

pub fn gradient(top: u32, bottom: u32) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(rgb(top), 0.),
        linear_color_stop(rgb(bottom), 1.),
    )
}

pub fn title(theme: Theme) -> Background {
    match theme {
        Theme::Xp => gradient(0x2d74ea, 0x0640ae),
        Theme::Mac => gradient(0xe4e4e4, 0xa7a7a7),
        _ => rgb(theme.palette().surface).into(),
    }
}

pub fn window_button(theme: Theme, close: bool) -> gpui::Div {
    let p = theme.palette();
    let button = div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .cursor_pointer();
    match theme {
        Theme::Xp => button
            .w(px(26.))
            .h(px(24.))
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(0xffffff))
            .bg(if close {
                gradient(0xee9c80, 0xb53a13)
            } else {
                gradient(0x7daaf8, 0x1c4fc9)
            })
            .hover(move |s| s.bg(rgb(if close { 0xe86f48 } else { 0x5a8df0 }))),
        Theme::Mac => button.w(px(20.)).h(px(24.)).hover(|s| s.opacity(0.75)),
        _ => button
            .size(px(36.))
            .rounded_md()
            .hover(move |s| s.bg(rgb(p.raised))),
    }
}

pub fn frame(size: Size<Pixels>, theme: Theme) -> impl IntoElement {
    use CursorStyle::*;
    use ResizeEdge::*;
    let (w, h) = (size.width, size.height);
    let d = px(5.);
    let zero = px(0.);
    let zones = [
        (Left, zero, d, d, h - d * 2., ResizeLeftRight),
        (Right, w - d, d, d, h - d * 2., ResizeLeftRight),
        (Top, d, zero, w - d * 2., d, ResizeUpDown),
        (Bottom, d, h - d, w - d * 2., d, ResizeUpDown),
        (TopLeft, zero, zero, d, d, ResizeUpLeftDownRight),
        (TopRight, w - d, zero, d, d, ResizeUpRightDownLeft),
        (BottomLeft, zero, h - d, d, d, ResizeUpRightDownLeft),
        (BottomRight, w - d, h - d, d, d, ResizeUpLeftDownRight),
    ];
    div()
        .absolute()
        .inset_0()
        .when(theme == Theme::Xp, |s| {
            s.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_3()
                    .border_color(rgb(0x0a50ce)),
            )
        })
        .when(theme == Theme::Mac, |s| {
            s.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(rgb(0x7a7a7a)),
            )
        })
        .children(
            zones
                .into_iter()
                .map(|(edge, x, y, width, height, cursor)| {
                    div()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(width)
                        .h(height)
                        .cursor(cursor)
                        .occlude()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            window.start_window_resize(edge);
                            cx.stop_propagation();
                        })
                }),
        )
}
