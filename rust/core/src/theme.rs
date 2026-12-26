//! 与 Qt 的 app_theme.cc 对应。所有颜色均为不含透明度的 sRGB。
use crate::icons;
use mundy::{ColorScheme, Interest, Preferences};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub surface: u32,
    pub raised: u32,
    pub text: u32,
    pub muted: u32,
    pub disabled: u32,
    pub border: u32,
    pub scrollbar: u32,
    pub accent: u32,
    pub on_accent: u32,
}

impl Palette {
    pub const LIGHT: Self = Self {
        surface: 0xf4f6f8,
        raised: 0xe7ecf2,
        text: 0x28374a,
        muted: 0x5b6a7e,
        disabled: 0x8491a3,
        border: 0xccd5e0,
        scrollbar: 0x7f8c9e,
        accent: 0x246fc4,
        on_accent: 0xffffff,
    };
    pub const DARK: Self = Self {
        surface: 0x191d24,
        raised: 0x282f3a,
        text: 0xe6ecf5,
        muted: 0xa2adbf,
        disabled: 0x68768a,
        border: 0x3c4758,
        scrollbar: 0x68768a,
        accent: 0x65adff,
        on_accent: 0x10151e,
    };

    pub fn new(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

/// 只在还没有保存偏好时读取一次，桌面服务不可用时使用浅色。
pub fn system_dark() -> bool {
    Preferences::once_blocking(Interest::ColorScheme, Duration::from_millis(150))
        .is_some_and(|p| p.color_scheme == ColorScheme::Dark)
}

pub fn toggle(dark: bool) -> (&'static [u8], &'static str) {
    if dark {
        (icons::SUN, "切换到浅色主题")
    } else {
        (icons::THEME, "切换到深色主题")
    }
}

pub const FORMATS_HINT: &str = "支持 JPEG、PNG、WebP、GIF、BMP";
pub const WELCOME: &str = "把文件夹拖到这里";

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(rgb: u32) -> f64 {
        let linear = |v: u8| {
            let x = f64::from(v) / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        let [_, r, g, b] = rgb.to_be_bytes();
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    #[test]
    fn palettes_match_qt_and_meet_contrast_thresholds() {
        let qt = include_str!("../../../app_theme.cc");
        for (id, p) in [("kLight", Palette::LIGHT), ("kDark", Palette::DARK)] {
            let colors = [
                p.surface,
                p.raised,
                p.text,
                p.muted,
                p.disabled,
                p.border,
                p.scrollbar,
                p.accent,
                p.on_accent,
            ];
            let source = qt
                .split_once(&format!("theme_colors {id}"))
                .unwrap()
                .1
                .split_once(';')
                .unwrap()
                .0;
            let values: Vec<_> = source
                .split('#')
                .skip(1)
                .map(|v| u32::from_str_radix(&v[..6], 16).unwrap())
                .collect();
            assert_eq!(values, colors);
            let check = |a, b, min| {
                let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
                assert!(a.max(b) / a.min(b) >= min, "{id}: {a} / {b}");
            };
            for bg in [p.surface, p.raised] {
                check(p.text, bg, 4.5);
                check(p.muted, bg, 4.5);
                check(p.accent, bg, 3.);
            }
            check(p.scrollbar, p.surface, 3.);
            check(p.on_accent, p.accent, 4.5);
        }
    }
}
