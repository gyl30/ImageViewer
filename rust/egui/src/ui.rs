pub mod menu;
pub mod window;

use crate::{
    Action,
    catalog::{Catalog, State, name},
    platform::{Settings, accepts_drop},
};
use eframe::egui::{
    self, Align, Color32, Context, FontData, FontDefinitions, FontId, Id, Key, Layout, Popup,
    RichText, TextStyle, Ui, Vec2, vec2,
};
use icons::raster;
pub use imageviewer_core::icons;
use imageviewer_core::{
    theme::{self, Theme},
    viewer::{Action as SharedAction, Command, Controls, Menu},
};

fn load_font(ctx: &Context) {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let families = [
        "Noto Sans CJK SC",
        "Source Han Sans SC",
        "Microsoft YaHei",
        "PingFang SC",
        "WenQuanYi Micro Hei",
        "Droid Sans Fallback",
        "SimHei",
        "Arial Unicode MS",
        "Noto Sans CJK JP",
    ];
    let Some(id) = families.iter().find_map(|family| {
        db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            ..Default::default()
        })
    }) else {
        return;
    };
    if let Some(data) = db.with_face_data(id, |bytes, index| {
        let mut data = FontData::from_owned(bytes.to_vec());
        data.index = index;
        data
    }) {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("CJK".into(), data.into());
        for family in fonts.families.values_mut() {
            family.push("CJK".into());
        }
        ctx.set_fonts(fonts);
    }
}

pub fn init(ctx: &Context, theme: Theme) {
    load_font(ctx);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    set_theme(ctx, theme);
}

pub fn active_theme(ctx: &Context) -> Theme {
    ctx.data(|d| d.get_temp(Id::new("theme")))
        .unwrap_or(Theme::Light)
}

pub fn color(n: u32) -> Color32 {
    let [_, r, g, b] = n.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub fn set_theme(ctx: &Context, theme: Theme) {
    ctx.data_mut(|d| d.insert_temp(Id::new("theme"), theme));
    ctx.set_theme(if theme.is_dark() {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.all_styles_mut(|style| {
        style.spacing.interact_size = vec2(30., 28.);
        style.spacing.button_padding = vec2(9., 5.);
        style.spacing.item_spacing = vec2(6., 6.);
        for role in [TextStyle::Button, TextStyle::Body] {
            style.text_styles.insert(role, FontId::proportional(15.));
        }
        let v = &mut style.visuals;
        let p = theme.palette();
        v.window_stroke.color = color(p.border);
        v.widgets.inactive.bg_fill = color(p.scrollbar);
        v.widgets.hovered.bg_fill = color(p.accent);
        v.widgets.active.bg_fill = color(p.accent);
        v.widgets.open.weak_bg_fill = color(p.raised);
        v.widgets.open.fg_stroke.color = color(p.text);
        v.extreme_bg_color = if theme.is_classic() {
            Color32::WHITE
        } else {
            color(p.raised)
        };
        v.panel_fill = color(p.surface);
        v.window_fill = color(p.surface);
        v.weak_text_color = Some(color(p.muted));
        v.widgets.noninteractive.bg_stroke.color = color(p.border);
        v.widgets.noninteractive.fg_stroke.color = color(p.text);
        v.widgets.inactive.fg_stroke.color = color(p.text);
        v.widgets.inactive.weak_bg_fill = color(p.raised);
        v.widgets.hovered.weak_bg_fill = color(p.raised);
        v.widgets.hovered.fg_stroke.color = color(p.text);
        v.widgets.hovered.bg_stroke.color = color(p.accent);
        v.widgets.active.weak_bg_fill = color(p.border);
        v.widgets.active.fg_stroke.color = color(p.text);
        v.selection.bg_fill = color(p.accent);
        v.selection.stroke.color = color(p.on_accent);
        v.hyperlink_color = color(p.accent);
    });
}

pub fn app_icon() -> egui::IconData {
    let img = raster(include_bytes!("../../../icons/app.svg"), 128);
    egui::IconData {
        rgba: img
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let c = pixel.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
        width: 128,
        height: 128,
    }
}

fn icon(ui: &Ui, svg: &'static [u8], size: f32) -> egui::Image<'static> {
    let ctx = ui.ctx();
    let theme = active_theme(ctx);
    let id = Id::new(("svg", svg, theme));
    let texture = ctx
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let handle = ctx.load_texture(
                "icon",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icons::SIZE as usize; 2],
                    &icons::rgba(svg, theme),
                ),
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
            handle
        });
    egui::Image::new((texture.id(), Vec2::splat(size)))
}

fn recent_shortcut(input: &egui::InputState) -> Option<usize> {
    const DIGITS: [Key; 9] = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    input.events.iter().find_map(|event| match event {
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if modifiers.alt && !modifiers.ctrl && !modifiers.shift && !modifiers.command => {
            DIGITS.iter().position(|k| k == key)
        }
        _ => None,
    })
}

pub fn copy_requested(input: &egui::InputState, index: usize) -> bool {
    let [egui::Event::Copy, rest @ ..] = &input.events[index..] else {
        return false;
    };
    // egui-winit 的 Copy 不带修饰键，后续首个 Key 记录按键变化前的状态。
    let modifiers = rest
        .iter()
        .find_map(|event| match event {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or(input.modifiers);
    !modifiers.shift && !modifiers.alt
}

pub fn gallery_action(cmd: Command, settings: &Settings) -> Option<Action> {
    use SharedAction::*;
    Some(match cmd {
        Command::Copy(Some(path)) => Action::Copy(path),
        Command::Run(action) => match action {
            Folder => Action::Folder,
            File => Action::File,
            Open(path) => Action::Open(path),
            PreviewPath(path) => Action::PreviewPath(path),
            RevealPath(path) => Action::Reveal(path),
            TrashPath(path) => Action::Trash(path),
            ClearCache => Action::ClearCache,
            Sort(key) => Action::Sort(crate::catalog::Sort {
                key,
                ..settings.sort
            }),
            Reverse => Action::Sort(crate::catalog::Sort {
                descending: !settings.sort.descending,
                ..settings.sort
            }),
            SetTheme(theme) => Action::SetTheme(theme),
            Help(_) => Action::Help,
            _ => return None,
        },
        _ => return None,
    })
}

pub fn toolbar(
    ui: &mut Ui,
    settings: &mut Settings,
    blocked: bool,
    selected: Option<&std::path::Path>,
) -> Option<Action> {
    let mut action = None;
    let mut show_recent = false;
    if !blocked {
        let popup_open = Popup::is_any_open(ui.ctx());
        ui.input(|i| {
            if let Some(path) = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.as_ref())
                .find(|p| accepts_drop(p))
            {
                action = Some(Action::Open(path.clone()));
                return;
            }
            if !i.focused {
                return;
            }
            if i.events.iter().any(|event| {
                matches!(event, egui::Event::Key {
                    key: Key::F1, pressed: true, modifiers, ..
                } if modifiers.is_none())
            }) {
                action = Some(Action::Help);
            }
            if let Some(modifiers) = i.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key: Key::O,
                    pressed: true,
                    modifiers,
                    ..
                } if modifiers.ctrl || modifiers.command => Some(modifiers),
                _ => None,
            }) {
                match (modifiers.alt, modifiers.shift) {
                    (true, false) => show_recent = true,
                    (false, true) => action = Some(Action::File),
                    (false, false) => action = Some(Action::Folder),
                    _ => {}
                }
            }
            if !popup_open
                && let Some(index) = recent_shortcut(i)
                && let Some(path) = settings.available_recent().nth(index)
            {
                action = Some(Action::Open(path.clone()));
            }
        });
    }
    if show_recent {
        settings.prune();
        menu::open(ui.ctx(), Menu::Recent, ui.min_rect().min + vec2(8., 42.));
    }
    let controls = Controls {
        settings,
        selected,
        preview: None,
    };
    if let Some(cmd) = window::toolbar(ui, &controls, blocked) {
        action = gallery_action(cmd, settings);
    }
    action
}

const EMPTY: &str = "此文件夹没有可读取的图片";
const FAILURE: &str = "无法读取此文件夹，请检查路径和访问权限";

pub fn empty(ui: &mut Ui, state: &State) {
    let other = "右键打开其他文件夹或图片";
    let (title, hint) = match state {
        State::Welcome => (theme::WELCOME, "右键打开文件夹或图片，也可按 Ctrl+O"),
        State::Scanning { .. } => ("正在查找图片…", ""),
        State::Failed => (FAILURE, other),
        State::Ready(_) => (EMPTY, other),
    };
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2. - 54.).max(0.));
        ui.add(icon(ui, icons::IMAGE, 48.));
        ui.add_space(6.);
        ui.label(RichText::new(title).size(19.));
        if hint.is_empty() {
            ui.spinner();
        } else {
            ui.weak(hint);
        }
    });
}

pub fn status(ui: &mut Ui, catalog: &Catalog, selected: Option<usize>, notice: Option<&str>) {
    let count = catalog.photos().len();
    let folder = name(&catalog.root);
    window::status(ui, false, |ui| {
        ui.horizontal_centered(|ui| {
            if let Some(message) = notice {
                ui.label(message);
                return;
            }
            let message = match &catalog.state {
                State::Welcome => "打开或拖入文件夹，开始浏览图片".into(),
                State::Scanning { .. } => format!("{folder} · 正在读取图片信息… {count} 张"),
                State::Ready(_) if count == 0 => format!("{folder} · {EMPTY}"),
                State::Ready(_) => format!("{folder} · {count} 张图片"),
                State::Failed => FAILURE.into(),
            };
            let label = ui.add(egui::Label::new(message).truncate());
            if let State::Ready(time) = catalog.state {
                label.on_hover_text(format!("{folder}\n扫描耗时 {:.2} 秒", time.as_secs_f32()));
            }
            if let State::Scanning { expected, .. } = catalog.state {
                if expected == 0 {
                    ui.spinner();
                } else {
                    ui.add(
                        egui::ProgressBar::new(count as f32 / expected as f32)
                            .desired_width(130.)
                            .desired_height(7.),
                    );
                }
            }
            let detail = catalog.selection_detail(selected);
            if !detail.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::Label::new(detail).truncate());
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_uses_the_modifiers_at_the_shortcut_even_if_all_keys_are_released() {
        use egui::{Event, Modifiers};
        for extra in [Modifiers::NONE, Modifiers::ALT, Modifiers::SHIFT] {
            let mut input = egui::InputState::default();
            input.events.push(Event::Copy);
            input.modifiers = Modifiers::CTRL | extra;
            assert_eq!(copy_requested(&input, 0), extra.is_none());
            input.events.push(Event::Key {
                key: Key::ControlLeft,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: input.modifiers,
            });
            input.modifiers = Modifiers::NONE;
            assert_eq!(copy_requested(&input, 0), extra.is_none());
        }
    }

    #[test]
    fn ctrl_alt_o_opens_recent_without_starting_a_folder_picker() {
        let ctx = Context::default();
        let mut settings = Settings::default();
        let modifiers = egui::Modifiers::CTRL | egui::Modifiers::ALT;
        let input = egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key: Key::O,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            assert!(toolbar(ui, &mut settings, false, None).is_none());
        });
        assert!(Popup::is_any_open(&ctx));
    }

    #[test]
    fn inactive_gallery_accepts_the_first_local_item_in_a_drop() {
        let ctx = Context::default();
        let path = std::path::PathBuf::from("../../tools/release/fixtures/color.png");
        let input = egui::RawInput {
            focused: false,
            dropped_files: vec![
                egui::DroppedFile::default(),
                #[cfg(unix)]
                egui::DroppedFile {
                    path: Some("/dev/null".into()),
                    ..Default::default()
                },
                egui::DroppedFile {
                    path: Some(path.clone()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut settings = Settings::default();
        let mut opened = None;
        let _ = ctx.run_ui(input, |ui| {
            if let Some(Action::Open(p)) = toolbar(ui, &mut settings, false, None) {
                opened = Some(p);
            }
        });
        assert_eq!(opened, Some(path));
    }
}
