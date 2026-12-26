use iced::{
    Color, Theme, border,
    widget::{button, container},
};
use imageviewer_core::theme::Palette;
use std::sync::LazyLock;

pub fn color(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color::from_rgb8(r, g, b)
}

pub fn theme(dark: bool) -> Theme {
    static THEMES: LazyLock<[Theme; 2]> = LazyLock::new(|| {
        [Palette::LIGHT, Palette::DARK].map(|p| {
            Theme::custom(
                "ImageViewer",
                iced::theme::Palette {
                    background: color(p.surface),
                    text: color(p.text),
                    primary: color(p.accent),
                    ..iced::theme::Palette::LIGHT
                },
            )
        })
    });
    THEMES[usize::from(dark)].clone()
}

pub fn palette(theme: &Theme) -> Palette {
    Palette::new(theme.extended_palette().is_dark)
}

pub fn panel(theme: &Theme) -> container::Style {
    let p = palette(theme);
    container::Style::default()
        .background(color(p.surface))
        .border(border::rounded(6).width(1).color(color(p.border)))
}

pub fn control(focus: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, state| {
        let p = palette(theme);
        let background = match state {
            button::Status::Pressed => Some(color(p.border).into()),
            button::Status::Hovered => Some(color(p.raised).into()),
            _ => None,
        };
        button::Style {
            background,
            text_color: color(if state == button::Status::Disabled {
                p.disabled
            } else {
                p.text
            }),
            border: border::rounded(5)
                .width(if focus { 2. } else { 0. })
                .color(color(p.accent)),
            ..Default::default()
        }
    }
}

pub fn primary(theme: &Theme, state: button::Status) -> button::Style {
    let p = palette(theme);
    button::Style {
        background: Some(color(p.accent).into()),
        text_color: color(p.on_accent),
        border: border::rounded(5)
            .width(2)
            .color(color(if state == button::Status::Active {
                p.accent
            } else {
                p.text
            })),
        ..Default::default()
    }
}
