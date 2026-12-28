//! 与 Qt 的 app_theme.cc 对应。所有颜色均为不含透明度的 sRGB。
use mundy::{ColorScheme, Interest, Preferences};
use serde::{Deserialize, Serialize};
use std::{sync::mpsc, time::Duration};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
    Xp,
    Mac,
}

impl Theme {
    pub const ALL: [Self; 4] = [Self::Light, Self::Dark, Self::Xp, Self::Mac];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::Xp => "Windows XP",
            Self::Mac => "Mac OS X 10.6",
        }
    }

    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub const fn is_classic(self) -> bool {
        matches!(self, Self::Xp | Self::Mac)
    }

    /// iced 和 GPUI 的标题栏共用按钮组宽度与两侧留白。
    pub fn toolbar_width(self, width: f32, window_buttons: bool) -> f32 {
        let reserved = match self {
            _ if !window_buttons => 0.,
            Self::Mac => 66.,
            Self::Xp => 88.,
            _ => 112.,
        };
        (width - reserved - 14.).max(0.)
    }

    pub const fn palette(self) -> Palette {
        match self {
            Self::Light => Palette::LIGHT,
            Self::Dark => Palette::DARK,
            Self::Xp => Palette::XP,
            Self::Mac => Palette::MAC,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

    pub const XP: Self = Self {
        surface: 0xece9d8,
        raised: 0xf6f5ed,
        text: 0x000000,
        muted: 0x4d4d4d,
        disabled: 0x8a877b,
        border: 0xaca899,
        scrollbar: 0x7794cd,
        accent: 0x316ac5,
        on_accent: 0xffffff,
    };
    pub const MAC: Self = Self {
        surface: 0xe8e8e8,
        raised: 0xf6f6f6,
        text: 0x000000,
        muted: 0x505050,
        disabled: 0x8a8a8a,
        border: 0xb0b0b0,
        scrollbar: 0x677f9b,
        accent: 0x2f6fcc,
        on_accent: 0xffffff,
    };
}

/// 桌面默认配色（包括门户的 NoPreference）表示未开启夜间模式。
pub(crate) fn system_dark() -> Option<bool> {
    Preferences::once_blocking(Interest::ColorScheme, Duration::from_millis(150))
        .map(|p| p.color_scheme == ColorScheme::Dark)
}

/// 后台回调只负责排队和唤醒。所有主题和窗口状态都在界面线程更新。
pub struct SystemTheme {
    _subscription: mundy::Subscription,
    changes: mpsc::Receiver<bool>,
}

impl SystemTheme {
    pub fn watch(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, changes) = mpsc::channel();
        let subscription = Preferences::subscribe(Interest::ColorScheme, move |p: Preferences| {
            if tx.send(p.color_scheme.is_dark()).is_ok() {
                wake();
            }
        });
        Self {
            _subscription: subscription,
            changes,
        }
    }

    pub fn update(&self, settings: &mut crate::platform::Settings) -> bool {
        let before = settings.theme();
        for dark in self.changes.try_iter() {
            settings.system_theme_changed(dark);
        }
        settings.theme() != before
    }
}

pub const OPEN_HINT: &str = "右键选择「打开」，或按 Ctrl+O";
pub const WELCOME: &str = "把图片或文件夹拖到这里";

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
        for (id, p) in [
            ("kLight", Palette::LIGHT),
            ("kDark", Palette::DARK),
            ("kXP", Palette::XP),
            ("kMac", Palette::MAC),
        ] {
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
            // XP 的原版滑块使用浅蓝色，按 Qt 的原色比对。
            if p != Palette::XP {
                check(p.scrollbar, p.surface, 3.);
            }
            check(p.on_accent, p.accent, 4.5);
        }
    }
}
