use super::{active_theme, color, icon, icons, menu};
use eframe::egui::{self, Align, Button, Color32, Layout, Panel, Rect, Response, Vec2, vec2};
use eframe::egui::{
    CursorIcon, Frame, PointerButton, Sense, Ui, ViewportCommand, viewport::ResizeDirection,
};
use imageviewer_core::{
    layout::BarHeights,
    theme::Theme,
    viewer::{Command, Controls, Tool},
};

pub fn frame<T>(ui: &mut Ui, draw: impl FnOnce(&mut Ui) -> T) -> T {
    let resizable = ui.input(|i| {
        let v = i.viewport();
        v.maximized != Some(true) && v.fullscreen != Some(true)
    });
    let (margin, border) = match active_theme(ui.ctx()) {
        Theme::Xp => (3, color(0x0a50ce)),
        Theme::Mac => (1, color(0x7a7a7a)),
        _ => (0, ui.visuals().panel_fill),
    };
    let frame = Frame::NONE
        .fill(border)
        .inner_margin(if resizable { margin } else { 0 });
    let result = frame.show(ui, |ui| {
        ui.painter()
            .rect_filled(ui.max_rect(), 0., ui.visuals().panel_fill);
        draw(ui)
    });
    if resizable && let Some(pos) = ui.ctx().pointer_hover_pos() {
        use ResizeDirection::*;
        let rect = ui
            .ctx()
            .content_rect()
            .shrink(imageviewer_core::layout::FRAME);
        if !rect.is_positive() {
            return result.inner;
        }
        let inside = rect.clamp(pos);
        let x = pos.x.total_cmp(&inside.x);
        let y = pos.y.total_cmp(&inside.y);
        use std::cmp::Ordering::*;
        let (direction, cursor) = match (x, y) {
            (Less, Less) => (NorthWest, CursorIcon::ResizeNwSe),
            (Less, Greater) => (SouthWest, CursorIcon::ResizeNeSw),
            (Greater, Greater) => (SouthEast, CursorIcon::ResizeNwSe),
            (Greater, Less) => (NorthEast, CursorIcon::ResizeNeSw),
            (Less, Equal) => (West, CursorIcon::ResizeHorizontal),
            (Greater, Equal) => (East, CursorIcon::ResizeHorizontal),
            (Equal, Less) => (North, CursorIcon::ResizeVertical),
            (Equal, Greater) => (South, CursorIcon::ResizeVertical),
            (Equal, Equal) => return result.inner,
        };
        ui.ctx().set_cursor_icon(cursor);
        if ui.input(|i| i.pointer.primary_pressed()) {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
    result.inner
}

fn maximize(ui: &Ui) {
    if !ui.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
}

fn gradient(ui: &Ui, rect: Rect, stops: &[(f32, u32)]) {
    let mut mesh = egui::Mesh::default();
    for &(t, rgb) in stops {
        let y = rect.top() + rect.height() * t;
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(egui::pos2(rect.left(), y), color(rgb));
        mesh.colored_vertex(egui::pos2(rect.right(), y), color(rgb));
        if i > 0 {
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    ui.painter().add(mesh);
}

fn title_style(ui: &mut Ui, theme: Theme) {
    match theme {
        Theme::Xp => {
            gradient(
                ui,
                ui.max_rect(),
                &[
                    (0., 0x3c8cf6),
                    (0.08, 0x2d74ea),
                    (0.18, 0x1462dd),
                    (0.55, 0x0a5ad8),
                    (0.88, 0x0853cf),
                    (1., 0x0640ae),
                ],
            );
            let v = ui.visuals_mut();
            v.override_text_color = Some(Color32::WHITE);
            v.widgets.hovered.weak_bg_fill = color(0x3476df);
            v.widgets.hovered.bg_stroke.color = color(0x91b7ff);
            v.selection.bg_fill = color(0x3476df);
            v.selection.stroke.color = color(0x91b7ff);
        }
        Theme::Mac => {
            gradient(
                ui,
                ui.max_rect(),
                &[(0., 0xe4e4e4), (0.05, 0xcfcfcf), (1., 0xa7a7a7)],
            );
            ui.painter().hline(
                ui.max_rect().x_range(),
                ui.max_rect().bottom() - 0.5,
                (1., color(0x515151)),
            );
            let v = ui.visuals_mut();
            v.selection.bg_fill = color(0xb4b4b4);
            v.selection.stroke.color = color(0x8e8e8e);
            v.widgets.active.weak_bg_fill = color(0xb4b4b4);
            v.widgets.hovered.bg_stroke.color = color(0xa0a0a0);
        }
        _ => {}
    }
    ui.spacing_mut().item_spacing.x = 2.;
    ui.spacing_mut().button_padding.x = 3.;
}

fn activated(response: &Response, label: &str) -> bool {
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label)
    });
    if response.has_focus() && response.clicked() {
        response.ctx.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, egui::Key::Space);
            input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        });
    }
    response.clicked()
}

fn window_button(ui: &mut Ui, theme: Theme, svg: &'static [u8], tip: &str) -> bool {
    let mut button = match theme {
        Theme::Mac => Button::new(icon(ui, svg, 14.))
            .frame(false)
            .min_size(vec2(18., 24.)),
        Theme::Xp => Button::new(icon(ui, svg, 16.))
            .min_size(vec2(26., 24.))
            .stroke((1., Color32::WHITE))
            .fill(color(if svg == icons::CLOSE {
                0xd9572f
            } else {
                0x3a72e6
            })),
        _ => Button::new(icon(ui, svg, 20.))
            .frame_when_inactive(false)
            .min_size(Vec2::splat(36.)),
    };
    if theme == Theme::Mac {
        button = button.image_tint_follows_text_color(false);
    }
    let response = ui.add(button).on_hover_text(tip);
    activated(&response, tip)
}

fn controls(ui: &mut Ui, theme: Theme) {
    let (fullscreen, maximized) = ui.input(|i| {
        let v = i.viewport();
        (v.fullscreen.unwrap_or(false), v.maximized.unwrap_or(false))
    });
    ui.spacing_mut().interact_size = vec2(18., 24.);
    ui.spacing_mut().button_padding = vec2(2., 2.);
    let (zoom, tip) = if maximized {
        (icons::RESTORE, "还原")
    } else {
        (icons::MAXIMIZE, "最大化")
    };
    let mut buttons = [(zoom, tip), (icons::MINIMIZE, "最小化")];
    if theme == Theme::Mac {
        buttons.reverse();
    }
    if window_button(ui, theme, icons::CLOSE, "关闭") {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    for (svg, tip) in buttons {
        if ui
            .add_enabled_ui(svg != zoom || !fullscreen, |ui| {
                window_button(ui, theme, svg, tip)
            })
            .inner
        {
            if svg == zoom {
                maximize(ui);
            } else {
                ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        }
    }
}

pub fn dialog_title(ui: &mut Ui, title: &str) -> bool {
    let theme = active_theme(ui.ctx());
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 32.),
        Layout::left_to_right(Align::Center),
        |ui| {
            title_style(ui, theme);
            ui.spacing_mut().interact_size = vec2(18., 24.);
            ui.spacing_mut().button_padding = vec2(2., 2.);
            ui.add_space(5.);
            if theme == Theme::Mac {
                let close = window_button(ui, theme, icons::CLOSE, "关闭");
                ui.painter().text(
                    ui.max_rect().center(),
                    egui::Align2::CENTER_CENTER,
                    title,
                    egui::FontId::proportional(15.),
                    ui.visuals().text_color(),
                );
                close
            } else {
                ui.label(
                    egui::RichText::new(title)
                        .strong()
                        .color(ui.visuals().text_color()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(5.);
                    window_button(ui, theme, icons::CLOSE, "关闭")
                })
                .inner
            }
        },
    )
    .inner
}

fn tool(ui: &mut Ui, item: &Tool, command: &mut Option<Command>) {
    let button = match item.icon {
        Some(svg) => Button::new(icon(ui, svg, 20.)),
        None => Button::new(&item.label),
    }
    .frame_when_inactive(item.checked)
    .min_size(Vec2::splat(32.));
    let button = if item.checked {
        button.selected(true)
    } else {
        button
    };
    let response = ui
        .add_enabled(item.enabled, button)
        .on_hover_text(&item.label);
    if activated(&response, &item.label) {
        match item.command {
            Command::Show(menu) => menu::open(ui.ctx(), menu, response.rect.left_bottom()),
            _ => *command = Some(item.command.clone()),
        }
    }
}

pub fn status(ui: &mut Ui, preview: bool, draw: impl FnOnce(&mut Ui)) {
    let separator = if preview { 0 } else { 1 };
    Panel::bottom("status")
        .frame(Frame::NONE.outer_margin(egui::Margin {
            top: separator,
            ..Default::default()
        }))
        .exact_size(BarHeights::for_window(preview).status + f32::from(separator))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            if active_theme(ui.ctx()) == Theme::Mac {
                gradient(ui, rect, &[(0., 0xd9d9d9), (1., 0xb6b6b6)]);
            }
            ui.painter().hline(
                rect.x_range(),
                rect.top() + 0.5,
                (1., ui.visuals().window_stroke.color),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(rect.shrink2(vec2(9., 0.))),
                draw,
            );
        });
}

pub fn toolbar(ui: &mut Ui, model: &Controls<'_>, blocked: bool) -> Option<Command> {
    let preview = model.preview.is_some();
    let theme = model.settings.theme();
    let reserve = match theme {
        Theme::Mac => 64.,
        Theme::Xp => 88.,
        _ => 116.,
    };
    let height = match (preview, theme.is_classic()) {
        (false, true) if model.selected.is_none() => 26.,
        (true, true) => 36.,
        (true, false) => BarHeights::PREVIEW.toolbar,
        (false, _) => BarHeights::GALLERY.toolbar - 1.,
    };
    let mut command = None;
    Panel::top("title")
        .frame(Frame::NONE)
        .exact_size(height)
        .show(ui, |ui| {
            if blocked {
                ui.disable();
            }
            title_style(ui, theme);
            ui.spacing_mut().interact_size.y = height.min(28.);
            ui.horizontal_centered(|ui| {
                let items = model.toolbar(preview, (ui.available_width() - reserve - 16.).max(0.));
                ui.add_space(5.);
                if theme == Theme::Mac {
                    ui.scope(|ui| controls(ui, theme));
                    ui.add_space(5.);
                }
                let split = items
                    .iter()
                    .position(|t| matches!(t.command, Command::Copy(_)))
                    .unwrap_or(items.len());
                for item in &items[..split] {
                    if item.command == Command::Label {
                        if preview {
                            ui.label(&item.label);
                        } else {
                            ui.painter().text(
                                ui.cursor().left_center() + vec2(5., 0.),
                                egui::Align2::LEFT_CENTER,
                                &item.label,
                                egui::FontId::proportional(15.),
                                ui.visuals().text_color(),
                            );
                        }
                    } else {
                        tool(ui, item, &mut command);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(5.);
                    if theme != Theme::Mac {
                        ui.scope(|ui| controls(ui, theme));
                        ui.add_space(5.);
                    }
                    for item in items[split..].iter().rev() {
                        tool(ui, item, &mut command);
                    }
                    let area = ui.allocate_response(ui.available_size(), Sense::click_and_drag());
                    if area.double_clicked() {
                        maximize(ui);
                    }
                    if area.drag_started_by(PointerButton::Primary) {
                        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                });
            });
            if !blocked
                && ui.input(|i| i.pointer.secondary_clicked())
                && ui.rect_contains_pointer(ui.max_rect())
                && let Some(pos) = ui.ctx().pointer_hover_pos()
            {
                menu::open(
                    ui.ctx(),
                    if preview {
                        imageviewer_core::viewer::Menu::Context
                    } else {
                        imageviewer_core::viewer::Menu::Background
                    },
                    pos,
                );
            }
        });
    command
}
