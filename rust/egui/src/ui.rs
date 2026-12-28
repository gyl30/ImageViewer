pub mod window;

use crate::{
    Action,
    catalog::{Catalog, SortKey, State, name},
    platform::{RecentGroup, Settings, accepts_drop},
};
use eframe::egui::{
    self, Align, Button, Color32, Context, FontData, FontDefinitions, FontId, Id, Key, Layout,
    Panel, Popup, Response, RichText, TextStyle, Ui, Vec2, vec2,
};
use icons::raster;
pub use imageviewer_core::icons;
use imageviewer_core::{
    layout::{BarHeights, FRAME},
    theme,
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

pub fn init(ctx: &Context, dark: Option<bool>) {
    load_font(ctx);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    if let Some(dark) = dark {
        set_theme(ctx, dark);
    }
    ctx.all_styles_mut(|style| {
        style.spacing.interact_size = vec2(30., 28.);
        style.spacing.button_padding = vec2(9., 5.);
        style.spacing.item_spacing = vec2(6., 6.);
        for role in [TextStyle::Button, TextStyle::Body] {
            style.text_styles.insert(role, FontId::proportional(15.));
        }
        let v = &mut style.visuals;
        let p = theme::Palette::new(v.dark_mode);
        let color = |n: u32| {
            let [_, r, g, b] = n.to_be_bytes();
            Color32::from_rgb(r, g, b)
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

pub fn set_theme(ctx: &Context, dark: bool) {
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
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
    let id = Id::new(("svg", svg));
    let texture = ctx
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let img = raster(svg, 96);
            let pixels = img
                .pixels()
                .iter()
                .map(|p| Color32::from_white_alpha(p.alpha()))
                .collect();
            let handle = ctx.load_texture(
                "icon",
                egui::ColorImage::new([96, 96], pixels),
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
            handle
        });
    egui::Image::new((texture.id(), Vec2::splat(size))).tint(ui.visuals().text_color())
}

pub fn icon_button(ui: &mut Ui, svg: &'static [u8], tip: &str) -> Response {
    let button = ui
        .add(
            Button::new(icon(ui, svg, 19.))
                .frame_when_inactive(false)
                .min_size(Vec2::splat(30.)),
        )
        .on_hover_text(tip);
    button
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, button.enabled(), tip));
    // 键盘激活按钮后，图库和预览不能再次用同一按键打开或切换图片。
    if button.has_focus() && button.clicked() {
        ui.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, Key::Space);
            input.consume_key(egui::Modifiers::NONE, Key::Enter);
        });
    }
    button
}

fn recent_shortcut(input: &egui::InputState, in_menu: bool) -> Option<usize> {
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
        } if (in_menu || modifiers.alt)
            && !modifiers.ctrl
            && !modifiers.shift
            && !modifiers.command =>
        {
            DIGITS.iter().position(|k| k == key)
        }
        _ => None,
    })
}

fn recent(ui: &mut Ui, settings: &Settings, group: Option<RecentGroup>) -> Option<Action> {
    let mut result = None;
    ui.set_min_width(190.);
    let mut entries = settings.available_recent(group).peekable();
    if entries.peek().is_none() {
        ui.weak("暂无最近记录");
    }
    let shortcut = ui.input(|i| recent_shortcut(i, true));
    let mut folders = true;
    for (i, path) in entries.enumerate() {
        if group.is_none() && folders && settings.images.contains(path) {
            folders = false;
            if i > 0 {
                ui.separator();
            }
        }
        let label = if group.is_some() {
            path.to_string_lossy()
        } else {
            name(path)
        };
        let mut button = Button::new(label).truncate();
        if i < 9 {
            button = button.shortcut_text(format!("Alt+{}", i + 1));
        }
        if ui
            .add(button)
            .on_hover_text(path.display().to_string())
            .clicked()
            || shortcut == Some(i)
        {
            result = Some(Action::Open(path.clone()));
            ui.close();
        }
    }
    result
}

fn sort_menu(ui: &mut Ui, settings: &Settings, result: &mut Option<Action>) {
    let mut sort = settings.sort;
    ui.menu_button("排序", |ui| {
        for (key, label) in [
            (SortKey::Name, "文件名"),
            (SortKey::Modified, "修改时间"),
            (SortKey::Size, "文件大小"),
        ] {
            ui.radio_value(&mut sort.key, key, label);
        }
        ui.separator();
        ui.checkbox(&mut sort.descending, "倒序");
        if sort != settings.sort {
            *result = Some(Action::Sort(sort));
            ui.close();
        }
    });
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

pub fn menu(
    ui: &mut Ui,
    catalog: &Catalog,
    settings: &Settings,
    index: Option<usize>,
) -> Option<Action> {
    let mut result = None;
    if let Some(i) = index {
        let path = &catalog.photos()[i].path;
        if ui.button("打开").clicked() {
            result = Some(Action::Preview(i));
        }
        file_actions(ui, Some(path), &mut result);
        ui.separator();
    }
    sort_menu(ui, settings, &mut result);
    if settings.available_recent(None).next().is_some() {
        ui.menu_button("最近打开", |ui| {
            for (label, group) in settings.recent_groups() {
                ui.menu_button(label, |ui| {
                    result = recent(ui, settings, Some(group));
                });
            }
        });
    }
    ui.separator();
    if ui.button("清理缩略图缓存").clicked() {
        result = Some(Action::ClearCache);
    }
    if ui.button("打开新文件夹").clicked() {
        result = Some(Action::Folder);
    }
    if result.is_some() {
        ui.close();
    }
    result
}

fn file_actions(ui: &mut Ui, selected: Option<&std::path::Path>, result: &mut Option<Action>) {
    for (label, action) in [
        ("复制图片路径  Ctrl+C", Action::Copy as fn(_) -> _),
        ("在文件管理器中显示", Action::Reveal),
        ("移到回收站  Delete", Action::Trash),
    ] {
        if ui
            .add_enabled(selected.is_some(), Button::new(label))
            .clicked()
            && let Some(path) = selected
        {
            *result = Some(action(path.to_owned()));
        }
    }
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
                && let Some(index) = recent_shortcut(i, false)
                && let Some(path) = settings.available_recent(None).nth(index)
            {
                action = Some(Action::Open(path.clone()));
            }
        });
    }
    let height = BarHeights::GALLERY.toolbar - FRAME;
    Panel::top("toolbar").exact_size(height).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            if ui
                .add(Button::new("打开").frame_when_inactive(false))
                .on_hover_text("打开文件夹  Ctrl+O")
                .clicked()
            {
                action = Some(Action::Folder);
            }
            let button = ui.add(Button::new("最近").frame_when_inactive(false));
            if show_recent || button.clicked() {
                settings.prune();
            }
            if show_recent {
                Popup::open_id(ui.ctx(), Popup::default_response_id(&button));
            }
            Popup::menu(&button).show(|ui| {
                if let Some(open) = recent(ui, settings, None) {
                    action = Some(open);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                window::controls(ui);
                let more = icon_button(ui, icons::MORE, "更多");
                let target = more.id.with("selected_path");
                if more.clicked() {
                    ui.data_mut(|data| {
                        data.insert_temp(target, selected.map(std::path::Path::to_owned))
                    });
                }
                Popup::menu(&more).show(|ui| {
                    let selected = ui
                        .data(|data| data.get_temp::<Option<std::path::PathBuf>>(target))
                        .flatten();
                    if ui.button("打开图片  Ctrl+Shift+O").clicked() {
                        action = Some(Action::File);
                    }
                    sort_menu(ui, settings, &mut action);
                    if ui.button("清理缩略图缓存").clicked() {
                        action = Some(Action::ClearCache);
                    }
                    ui.separator();
                    file_actions(ui, selected.as_deref(), &mut action);
                    if action.is_some() {
                        ui.close();
                    }
                });
                let (svg, tip) = theme::toggle(ui.visuals().dark_mode);
                if icon_button(ui, svg, tip).clicked() {
                    action = Some(Action::Theme);
                }
                if icon_button(ui, icons::HELP, "快捷键  F1").clicked() {
                    action = Some(Action::Help);
                }
                window::drag_area(ui);
            });
        });
    });
    action
}

const EMPTY: &str = "此文件夹没有可读取的图片";
const FAILURE: &str = "无法读取此文件夹，请检查路径和访问权限";

pub fn empty(ui: &mut Ui, state: &State) -> Option<Action> {
    let (title, button) = match state {
        State::Welcome => (theme::WELCOME, "打开文件夹"),
        State::Scanning { .. } => ("正在查找图片…", ""),
        State::Failed => (FAILURE, "打开其他文件夹"),
        State::Ready(_) => (EMPTY, "打开其他文件夹"),
    };
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2. - 86.).max(0.));
        ui.add(icon(ui, icons::IMAGE, 48.).tint(ui.visuals().weak_text_color()));
        ui.add_space(6.);
        ui.label(RichText::new(title).size(19.));
        if button.is_empty() {
            ui.spinner();
            return None;
        }
        if !matches!(state, State::Failed) {
            ui.weak(theme::FORMATS_HINT);
        }
        ui.add_space(10.);
        let text = ui.visuals().selection.stroke.color;
        let open = Button::new(RichText::new(button).color(text))
            .fill(ui.visuals().selection.bg_fill)
            .min_size(vec2(128., 38.));
        if ui.add(open).clicked()
            || ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space))
        {
            Some(Action::Folder)
        } else {
            None
        }
    })
    .inner
}

pub fn status(ui: &mut Ui, catalog: &Catalog, selected: Option<usize>, notice: Option<&str>) {
    let count = catalog.photos().len();
    let folder = name(&catalog.root);
    Panel::bottom("status")
        .exact_size(BarHeights::GALLERY.status - FRAME)
        .show(ui, |ui| {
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
