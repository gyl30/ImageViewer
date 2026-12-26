pub mod window;

use crate::{
    Action,
    catalog::{Catalog, SortKey, State, name},
    platform::Settings,
};
use eframe::egui::{
    self, Align, Button, Color32, Context, FontData, FontDefinitions, FontId, Id, Key, Layout,
    Popup, Response, RichText, TextStyle, Ui, Vec2, vec2,
};
use icons::raster;
pub use imageviewer_core::icons;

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
        let (surface, raised, text, border, accent) = if v.dark_mode {
            (0x191d24, 0x282f3a, 0xe6ecf5, 0x3c4758, 0x65adff)
        } else {
            (0xf4f6f8, 0xe7ecf2, 0x28374a, 0xccd5e0, 0x246fc4)
        };
        let color = |n: u32| Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8);
        v.panel_fill = color(surface);
        v.window_fill = color(surface);
        v.widgets.noninteractive.bg_stroke.color = color(border);
        v.widgets.noninteractive.fg_stroke.color = color(text);
        v.widgets.inactive.fg_stroke.color = color(text);
        v.widgets.inactive.weak_bg_fill = color(raised);
        v.widgets.hovered.weak_bg_fill = color(border);
        v.selection.bg_fill = color(accent);
        v.selection.stroke.color = if v.dark_mode {
            color(0x10151e)
        } else {
            Color32::WHITE
        };
        v.hyperlink_color = color(accent);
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
    // 键盘激活按钮后，图库和预览不能再次用同一按键打开或切换图片。
    if button.has_focus() && button.clicked() {
        ui.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, Key::Space);
            input.consume_key(egui::Modifiers::NONE, Key::Enter);
        });
    }
    button
}

fn recent(ui: &mut Ui, settings: &Settings) -> Option<Action> {
    let mut result = None;
    ui.set_min_width(190.);
    if settings.recent().next().is_none() {
        ui.weak("暂无最近记录");
    }
    for (i, path) in settings.recent().enumerate() {
        if i > 0 && i == settings.folders.len() {
            ui.separator();
        }
        let mut button = Button::new(name(path)).truncate();
        if i < 9 {
            button = button.shortcut_text(format!("Alt+{}", i + 1));
        }
        if ui
            .add(button)
            .on_hover_text(path.display().to_string())
            .clicked()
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
        if ui.button("复制图片路径").clicked() {
            ui.ctx().copy_text(path.display().to_string());
            result = Some(Action::Notice("已复制图片路径"));
        }
        if ui.button("在文件管理器中显示").clicked() {
            result = Some(Action::Reveal(path.clone()));
        }
        ui.separator();
        if ui.button("移到回收站").clicked() {
            result = Some(Action::Trash(path.clone()));
        }
        ui.separator();
    }
    sort_menu(ui, settings, &mut result);
    if settings.recent().next().is_some() {
        ui.menu_button("最近打开", |ui| {
            result = recent(ui, settings);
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

pub fn toolbar(ui: &mut Ui, settings: &mut Settings, blocked: bool) -> Option<Action> {
    let mut action = None;
    let mut show_recent = false;
    if !blocked {
        ui.input(|i| {
            if let Some(path) = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.as_ref())
                .find(|p| p.exists())
            {
                action = Some(Action::Open(path.clone()));
                return;
            }
            if !i.focused {
                return;
            }
            if i.key_pressed(Key::F1) {
                action = Some(Action::Help);
            }
            if (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(Key::O) {
                if i.modifiers.alt {
                    show_recent = true;
                } else {
                    action = Some(if i.modifiers.shift {
                        Action::File
                    } else {
                        Action::Folder
                    });
                }
            }
            if i.modifiers.alt {
                let digits = [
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
                if let Some(index) = digits.iter().position(|k| i.key_pressed(*k))
                    && let Some(path) = settings.recent().nth(index)
                {
                    action = Some(Action::Open(path.clone()));
                }
            }
        });
    }
    egui::Panel::top("toolbar").exact_size(44.).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            if ui
                .add(Button::new("打开文件夹").frame_when_inactive(false))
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
                if let Some(open) = recent(ui, settings) {
                    action = Some(open);
                }
            });
            sort_menu(ui, settings, &mut action);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                window::controls(ui);
                let more = icon_button(ui, icons::MORE, "更多");
                Popup::menu(&more).show(|ui| {
                    for (label, cmd) in [
                        ("打开图片  Ctrl+Shift+O", Action::File),
                        ("清理缩略图缓存", Action::ClearCache),
                        ("切换主题", Action::Theme),
                        ("快捷键  F1", Action::Help),
                    ] {
                        if ui.button(label).clicked() {
                            action = Some(cmd);
                            ui.close();
                        }
                    }
                });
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
        State::Welcome => ("把文件夹拖到这里", "打开文件夹"),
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
            ui.weak("支持 JPEG、PNG、WebP、GIF、BMP");
        }
        ui.add_space(10.);
        let text = if ui.visuals().dark_mode {
            Color32::from_rgb(16, 21, 30)
        } else {
            Color32::WHITE
        };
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
    egui::Panel::bottom("status")
        .exact_size(32.)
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
                if let Some(p) = selected.and_then(|index| catalog.photos().get(index)) {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(format!(
                                "{} | {}x{} | {}",
                                name(&p.path),
                                p.width,
                                p.height,
                                crate::file_size(p.bytes)
                            ))
                            .truncate(),
                        );
                    });
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inactive_gallery_accepts_the_first_local_item_in_a_drop() {
        let ctx = Context::default();
        let path = std::path::PathBuf::from("../../tools/release/fixtures/color.png");
        let input = egui::RawInput {
            focused: false,
            dropped_files: vec![
                egui::DroppedFile::default(),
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
            if let Some(Action::Open(p)) = toolbar(ui, &mut settings, false) {
                opened = Some(p);
            }
        });
        assert_eq!(opened, Some(path));
    }
}
