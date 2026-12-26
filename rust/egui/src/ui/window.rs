use super::{icon_button, icons};
use eframe::egui::{
    CursorIcon, Frame, PointerButton, Sense, Ui, ViewportCommand, viewport::ResizeDirection,
};

pub fn frame<T>(ui: &mut Ui, draw: impl FnOnce(&mut Ui) -> T) -> T {
    let resizable = ui.input(|i| {
        let v = i.viewport();
        v.maximized != Some(true) && v.fullscreen != Some(true)
    });
    let margin = if resizable {
        imageviewer_core::layout::FRAME as i8
    } else {
        0
    };
    let frame = Frame::NONE
        .fill(ui.visuals().panel_fill)
        .inner_margin(margin);
    let result = frame.show(ui, draw);
    if resizable && let Some(pos) = ui.ctx().pointer_hover_pos() {
        use ResizeDirection::*;
        let rect = ui.ctx().content_rect().shrink(f32::from(margin));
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

pub fn controls(ui: &mut Ui) {
    let (fullscreen, maximized) = ui.input(|i| {
        let v = i.viewport();
        (v.fullscreen.unwrap_or(false), v.maximized.unwrap_or(false))
    });
    if icon_button(ui, icons::CLOSE, "关闭").clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    let (icon, tip) = if maximized {
        (icons::RESTORE, "还原")
    } else {
        (icons::MAXIMIZE, "最大化")
    };
    if ui
        .add_enabled_ui(!fullscreen, |ui| icon_button(ui, icon, tip))
        .inner
        .clicked()
    {
        maximize(ui);
    }
    if icon_button(ui, icons::MINIMIZE, "最小化").clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    ui.separator();
}

pub fn drag_area(ui: &mut Ui) {
    let area = ui.allocate_response(ui.available_size(), Sense::click_and_drag());
    if area.double_clicked() {
        maximize(ui);
    }
    if area.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}
