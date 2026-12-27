use super::{
    PreviewSettings,
    view::{Change, Mode},
};
use crate::ui::{icon_button, icons, window};
use eframe::egui::{self, Align, Event, InputState, Key, Layout, PointerButton, Popup, Ui};

pub(super) enum Command {
    Back,
    Previous,
    Next,
    First,
    Last,
    View(Change),
    Scroll(Key),
    Fullscreen,
    Play,
    Theme,
    Help,
    Copy,
    Reveal,
    Trash,
}

use Command::*;

pub(super) fn shortcut(input: &InputState, fullscreen: bool) -> Option<Command> {
    input.events.iter().find_map(|event| {
        let Event::Key {
            key,
            modifiers,
            pressed: true,
            ..
        } = event
        else {
            return None;
        };
        let ctrl = modifiers.command || modifiers.ctrl;
        Some(match (key, ctrl, modifiers.shift) {
            (Key::ArrowLeft | Key::Backspace, _, _) => Previous,
            (Key::ArrowRight | Key::Space, _, _) => Next,
            (Key::Home, _, _) => First,
            (Key::End, _, _) => Last,
            (Key::Escape, _, _) if fullscreen => Fullscreen,
            (Key::Escape, _, _) => Back,
            _ if modifiers.alt => return None,
            (Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown, false, false) => {
                Scroll(*key)
            }
            (Key::H, true, true) => View(Change::Vertical),
            (Key::H, true, false) => View(Change::Horizontal),
            (Key::L, true, false) => View(Change::Left),
            (Key::R, true, false) => View(Change::Right),
            (Key::Num0, _, false) => View(Change::Mode(Mode::Fit)),
            (Key::Num1, true, false) => View(Change::Mode(Mode::Actual)),
            (Key::Num2, true, false) => View(Change::Mode(Mode::Width)),
            (Key::Plus, _, _) => View(Change::Zoom(1.2)),
            (Key::Equals, _, _) if !ctrl || modifiers.shift => View(Change::Zoom(1.2)),
            (Key::Minus, _, false) => View(Change::Zoom(1. / 1.2)),
            (Key::H, false, false) => Previous,
            (Key::L, false, false) => Next,
            (Key::Q, false, false) => Back,
            (Key::F11 | Key::F, false, false) => Fullscreen,
            (Key::F1, false, false) => Help,
            (Key::F5, false, false) => Play,
            (Key::Delete, false, false) => Trash,
            _ => return None,
        })
    })
}

pub(super) fn pointer(input: &InputState) -> Option<Command> {
    if input.pointer.button_pressed(PointerButton::Extra1) {
        Some(Previous)
    } else if input.pointer.button_pressed(PointerButton::Extra2) {
        Some(Next)
    } else {
        None
    }
}

fn mode_label(mode: Mode) -> (&'static [u8], &'static str) {
    match mode {
        Mode::Fit => (icons::FIT, "适应窗口  Ctrl+0"),
        Mode::Actual => (icons::ACTUAL_SIZE, "1:1  Ctrl+1"),
        Mode::Width => (icons::FIT_WIDTH, "适应宽度  Ctrl+2"),
    }
}

fn mode_menu(ui: &mut Ui, mode: Mode, cmd: &mut Option<Command>) {
    for choice in [Mode::Fit, Mode::Actual, Mode::Width] {
        if ui.radio(choice == mode, mode_label(choice).1).clicked() {
            *cmd = Some(View(Change::Mode(choice)));
            ui.close();
        }
    }
}

fn menu_item(ui: &mut Ui, cmd: &mut Option<Command>, label: &str, command: Command) {
    if ui.button(label).clicked() {
        *cmd = Some(command);
        ui.close();
    }
}

pub(super) fn menu_area(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    let height = ui.ctx().content_rect().height();
    if height < 560. {
        egui::ScrollArea::vertical()
            .max_height(height - 64.)
            .show(ui, draw);
    } else {
        draw(ui);
    }
}

pub(super) fn context_menu(
    ui: &mut Ui,
    mode: Mode,
    playing: bool,
    fullscreen: bool,
    cmd: &mut Option<Command>,
) {
    ui.set_min_width(184.);
    paths(ui, cmd);
    ui.separator();
    mode_menu(ui, mode, cmd);
    ui.separator();
    menu_item(ui, cmd, "左转  Ctrl+L", View(Change::Left));
    menu_item(ui, cmd, "右转  Ctrl+R", View(Change::Right));
    ui.separator();
    menu_item(
        ui,
        cmd,
        if playing {
            "暂停幻灯片  F5"
        } else {
            "播放幻灯片  F5"
        },
        Play,
    );
    window_menu(ui, fullscreen, cmd);
}

fn paths(ui: &mut Ui, cmd: &mut Option<Command>) {
    menu_item(ui, cmd, "复制图片路径", Copy);
    menu_item(ui, cmd, "在文件管理器中显示", Reveal);
}

fn window_menu(ui: &mut Ui, fullscreen: bool, cmd: &mut Option<Command>) {
    menu_item(
        ui,
        cmd,
        if fullscreen {
            "退出全屏  F11"
        } else {
            "全屏  F11"
        },
        Fullscreen,
    );
    menu_item(
        ui,
        cmd,
        imageviewer_core::theme::toggle(ui.visuals().dark_mode).1,
        Theme,
    );
    menu_item(ui, cmd, "快捷键  F1", Help);
    ui.separator();
    menu_item(ui, cmd, "移到回收站  Delete", Trash);
}

fn more_menu(
    ui: &mut Ui,
    settings: &mut PreviewSettings,
    compact: bool,
    playing: bool,
    fullscreen: bool,
    cmd: &mut Option<Command>,
) {
    ui.set_min_width(184.);
    menu_item(ui, cmd, "左转  Ctrl+L", View(Change::Left));
    if compact {
        menu_item(ui, cmd, "右转  Ctrl+R", View(Change::Right));
        if !playing {
            menu_item(ui, cmd, "播放幻灯片  F5", Play);
        }
    }
    menu_item(ui, cmd, "水平翻转  Ctrl+H", View(Change::Horizontal));
    menu_item(ui, cmd, "垂直翻转  Ctrl+Shift+H", View(Change::Vertical));
    ui.separator();
    ui.checkbox(&mut settings.looping, "循环播放");
    ui.horizontal(|ui| {
        ui.label("播放间隔");
        ui.add(
            egui::DragValue::new(&mut settings.seconds)
                .range(1..=60)
                .suffix(" 秒"),
        );
    });
    ui.separator();
    paths(ui, cmd);
    ui.separator();
    window_menu(ui, fullscreen, cmd);
}

pub(super) fn toolbar(
    ui: &mut Ui,
    settings: &mut PreviewSettings,
    index: usize,
    count: usize,
    playing: bool,
    fullscreen: bool,
    cmd: &mut Option<Command>,
) {
    ui.spacing_mut().item_spacing.x = 2.;
    ui.spacing_mut().button_padding.x = 4.;
    ui.horizontal_centered(|ui| {
        if icon_button(ui, icons::GRID, "返回图库（Esc）").clicked() {
            *cmd = Some(Back);
        }
        ui.separator();
        ui.add_enabled_ui(index > 0, |ui| {
            if icon_button(ui, icons::PREVIOUS, "上一张（H / ← / Backspace）").clicked() {
                *cmd = Some(Previous);
            }
        });
        ui.label(format!("{} / {count}", index + 1));
        ui.add_enabled_ui(index + 1 < count, |ui| {
            if icon_button(ui, icons::NEXT, "下一张（L / → / Space）").clicked() {
                *cmd = Some(Next);
            }
        });
        ui.separator();
        let (icon, tip) = mode_label(settings.mode);
        let mode = icon_button(ui, icon, tip);
        Popup::menu(&mode).show(|ui| mode_menu(ui, settings.mode, cmd));
        for (icon, tip, change) in [
            (icons::ZOOM_OUT, "缩小（-）", Change::Zoom(1. / 1.2)),
            (icons::ZOOM_IN, "放大（+）", Change::Zoom(1.2)),
        ] {
            if icon_button(ui, icon, tip).clicked() {
                *cmd = Some(View(change));
            }
        }
        // 为窗口控制和“更多”保留空间，页码较长时也能收起次要操作。
        let compact = ui.available_width() < 250.;
        let (play_icon, play_tip) = if playing {
            (icons::PAUSE, "暂停幻灯片（F5）")
        } else {
            (icons::PLAY, "播放幻灯片（F5）")
        };
        let mut focus_more = false;
        for (visible, icon, tip, command) in [
            (
                !compact,
                icons::ROTATE_RIGHT,
                "右转（Ctrl+R）",
                View(Change::Right),
            ),
            (!compact || playing, play_icon, play_tip, Play),
        ] {
            if !visible {
                // 保留收起按钮的 ID，避免后续按钮继承它的键盘焦点。
                focus_more |= ui.memory(|m| m.has_focus(ui.next_auto_id()));
                ui.skip_ahead_auto_ids(1);
            } else if icon_button(ui, icon, tip).clicked() {
                *cmd = Some(command);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            window::controls(ui);
            let more = icon_button(ui, icons::MORE, "更多");
            if focus_more {
                more.request_focus();
            }
            Popup::menu(&more)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    menu_area(ui, |ui| {
                        more_menu(ui, settings, compact, playing, fullscreen, cmd)
                    })
                });
            window::drag_area(ui);
        });
    });
}
