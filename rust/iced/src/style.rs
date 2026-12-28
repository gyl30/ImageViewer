use iced::{
    Color, Theme, border,
    widget::{button, container, scrollable},
};
use imageviewer_core::theme::{Palette, Theme as AppTheme};
use std::sync::LazyLock;

pub fn color(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color::from_rgb8(r, g, b)
}

static THEMES: LazyLock<[(AppTheme, Theme); 4]> = LazyLock::new(|| {
    AppTheme::ALL.map(|kind| {
        let p = kind.palette();
        (
            kind,
            Theme::custom(
                kind.label(),
                iced::theme::Palette {
                    background: color(p.surface),
                    text: color(p.text),
                    primary: color(p.accent),
                    ..iced::theme::Palette::LIGHT
                },
            ),
        )
    })
});

pub fn theme(kind: AppTheme) -> Theme {
    THEMES
        .iter()
        .find(|(key, _)| *key == kind)
        .expect("内置主题")
        .1
        .clone()
}

pub fn palette(theme: &Theme) -> Palette {
    THEMES
        .iter()
        .find(|(_, value)| value == theme)
        .map_or(Palette::LIGHT, |(key, _)| key.palette())
}

pub fn gradient(top: u32, bottom: u32) -> iced::gradient::Linear {
    iced::gradient::Linear::new(iced::Degrees(180.))
        .add_stop(0., color(top))
        .add_stop(1., color(bottom))
}

pub fn tool(
    kind: AppTheme,
    focus: bool,
    checked: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, state| {
        let p = kind.palette();
        let mut style = control(focus)(t, state);
        if kind == AppTheme::Xp {
            style.text_color = iced::Color::WHITE;
        }
        if checked || state == button::Status::Hovered {
            let (bg, edge) = match kind {
                AppTheme::Xp => (0x3476df, 0x91b7ff),
                AppTheme::Mac if checked => (0xb4b4b4, 0x8e8e8e),
                _ => (p.raised, p.border),
            };
            style.background = Some(color(bg).into());
            if !focus {
                style.border = border::rounded(4).width(1).color(color(edge));
            }
        }
        if focus && kind == AppTheme::Xp {
            style.border.color = iced::Color::WHITE;
        }
        style
    }
}

pub fn scrollbar(theme: &Theme, state: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, state);
    let p = palette(theme);
    let active = matches!(
        state,
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged: true,
            ..
        } | scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered: true,
            ..
        }
    );
    style.vertical_rail.scroller.background =
        color(if active { p.accent } else { p.scrollbar }).into();
    style
}

pub fn menu_item(focus: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |t, state| {
        let mut style = control(false)(t, state);
        if focus || matches!(state, button::Status::Hovered | button::Status::Pressed) {
            let p = palette(t);
            style.background = Some(color(p.accent).into());
            style.text_color = color(p.on_accent);
        }
        style
    }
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
