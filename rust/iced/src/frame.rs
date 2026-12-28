use crate::{
    Message,
    style::{self, color},
};
use iced::{
    Element, Fill, Size, border, mouse,
    widget::{button, container, image, mouse_area, pin, row, space, stack, text, tooltip},
    window,
};
use imageviewer_core::{
    icons::{self, Cache, SIZE},
    theme::Theme,
};

pub fn available(width: f32, fullscreen: bool, theme: Theme) -> f32 {
    let reserved = if fullscreen {
        0.
    } else {
        match theme {
            Theme::Mac => 66.,
            Theme::Xp => 88.,
            _ => 112.,
        }
    };
    (width - reserved - 14.).max(0.)
}

pub fn title(theme: Theme) -> container::Style {
    let style = container::Style::default();
    match theme {
        Theme::Xp => style
            .background(
                iced::gradient::Linear::new(iced::Degrees(180.))
                    .add_stop(0., color(0x3c8cf6))
                    .add_stop(0.08, color(0x2d74ea))
                    .add_stop(0.18, color(0x1462dd))
                    .add_stop(0.55, color(0x0a5ad8))
                    .add_stop(0.88, color(0x0853cf))
                    .add_stop(1., color(0x0640ae)),
            )
            .color(iced::Color::WHITE),
        Theme::Mac => style.background(style::gradient(0xe4e4e4, 0xa7a7a7)),
        _ => style.background(color(theme.palette().surface)),
    }
}

pub fn control(
    theme: Theme,
    cache: &Cache<image::Handle>,
    label: &'static str,
    svg: &'static [u8],
    message: Message,
) -> Element<'static, Message> {
    let (width, height, size) = match theme {
        Theme::Mac => (20, 24, 14),
        Theme::Xp => (26, 24, 16),
        _ => (36, 36, 20),
    };
    let handle = cache.get(svg, theme, |pixels| {
        image::Handle::from_rgba(SIZE, SIZE, pixels)
    });
    let icon = image(handle).width(size).height(size);
    let control = button(container(icon).center_x(width).center_y(height))
        .padding(0)
        .on_press(message)
        .style(move |t, state| {
            let mut style = style::control(false)(t, state);
            if theme == Theme::Xp {
                let (top, bottom) = if svg == icons::CLOSE {
                    (0xee9c80, 0xb53a13)
                } else {
                    (0x7daaf8, 0x1c4fc9)
                };
                style.background = Some(style::gradient(top, bottom).into());
                style.border = border::rounded(3).width(1).color(iced::Color::WHITE);
                if state == button::Status::Hovered {
                    style.background = Some(color(top).into());
                }
            }
            style
        });
    tooltip(control, text(label).size(13), tooltip::Position::Bottom)
        .style(style::panel)
        .gap(5)
        .into()
}

pub fn controls(
    id: window::Id,
    maximized: bool,
    theme: Theme,
    cache: &Cache<image::Handle>,
) -> Element<'static, Message> {
    let close = control(theme, cache, "关闭", icons::CLOSE, Message::Close(id));
    let minimize = control(
        theme,
        cache,
        "最小化",
        icons::MINIMIZE,
        Message::Minimize(id),
    );
    let (label, svg) = if maximized {
        ("还原", icons::RESTORE)
    } else {
        ("最大化", icons::MAXIMIZE)
    };
    let maximize = control(theme, cache, label, svg, Message::ToggleMaximize(id));
    if theme == Theme::Mac {
        row![close, minimize, maximize].into()
    } else {
        row![minimize, maximize, close]
            .spacing(if theme == Theme::Xp { 2 } else { 0 })
            .into()
    }
}

pub fn frame<'a>(
    content: Element<'a, Message>,
    id: window::Id,
    size: Size,
    theme: Theme,
) -> Element<'a, Message> {
    use mouse::Interaction::*;
    use window::Direction::*;
    let (w, h, d) = (size.width, size.height, 5.);
    let zones = [
        (West, 0., d, d, h - 2. * d, ResizingHorizontally),
        (East, w - d, d, d, h - 2. * d, ResizingHorizontally),
        (North, d, 0., w - 2. * d, d, ResizingVertically),
        (South, d, h - d, w - 2. * d, d, ResizingVertically),
        (NorthWest, 0., 0., d, d, ResizingDiagonallyDown),
        (NorthEast, w - d, 0., d, d, ResizingDiagonallyUp),
        (SouthWest, 0., h - d, d, d, ResizingDiagonallyUp),
        (SouthEast, w - d, h - d, d, d, ResizingDiagonallyDown),
    ];
    let mut layers = stack![content];
    if theme.is_classic() {
        layers = layers.push(container(space().width(Fill).height(Fill)).style(move |_| {
            let (width, c) = if theme == Theme::Xp {
                (3, 0x0a50ce)
            } else {
                (1, 0x7a7a7a)
            };
            container::Style::default().border(border::width(width).color(color(c)))
        }));
    }
    for (edge, x, y, width, height, cursor) in zones {
        let zone = mouse_area(space().width(width).height(height))
            .interaction(cursor)
            .on_press(Message::Resize(id, edge));
        layers = layers.push(pin(zone).x(x).y(y));
    }
    layers.into()
}
