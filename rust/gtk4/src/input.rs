use super::{Event, Queue, Screen};
use gtk4::{self as gtk, gdk, gio, glib::Propagation, prelude::*};
use imageviewer_core::{
    platform::accepts_drop,
    viewer::{Action, Menu},
};
use std::{cell::Cell, rc::Rc};

pub(super) fn pointer_position(
    canvas: &super::Canvas,
    position: Option<(f64, f64)>,
) -> Option<[f32; 2]> {
    let native = canvas.native()?;
    let (x, y) = position.or_else(|| {
        let pointer = canvas.display().default_seat()?.pointer()?;
        let (x, y, _) = native.surface()?.device_position(&pointer)?;
        Some((x, y))
    })?;
    let (dx, dy) = native.surface_transform();
    let point = gtk::graphene::Point::new((x + dx) as f32, (y + dy) as f32);
    let local = native.compute_point(canvas, &point)?;
    canvas
        .contains(local.x().into(), local.y().into())
        .then_some([local.x(), local.y()])
}

pub fn connect(screen: &Screen, queue: &Queue) {
    let preview = screen.preview;
    let canvas = &screen.canvas;
    let send = queue.clone();
    let keys = gtk::EventControllerKey::new();
    let recent = screen.toolbar.recent.clone();
    let target = canvas.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(name) = key.name() else {
            return Propagation::Proceed;
        };
        let ctrl = mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::META_MASK);
        if Menu::shortcut(
            &name,
            ctrl,
            mods.contains(gdk::ModifierType::SHIFT_MASK),
            mods.contains(gdk::ModifierType::ALT_MASK),
            preview,
        )
        .is_some()
        {
            recent.popup();
            return Propagation::Stop;
        }
        if matches!(name.as_str(), "Tab" | "ISO_Left_Tab")
            || (!ctrl
                && matches!(
                    name.as_str(),
                    "space" | "Return" | "Delete" | "Left" | "Right" | "Up" | "Down"
                )
                && !target.upgrade().is_some_and(|c| c.has_focus()))
        {
            return Propagation::Proceed;
        }
        if matches!(name.as_str(), "Home" | "End")
            && let Some(canvas) = target.upgrade()
        {
            canvas.grab_focus();
        }
        if name == "c" && ctrl {
            send.send(Event::Copy(preview, None));
        } else {
            let key = match name.as_str() {
                "Page_Up" => "pageup",
                "Page_Down" => "pagedown",
                key => key,
            };
            send.send(Event::Key(key.to_owned(), mods, preview));
        }
        Propagation::Stop
    });
    screen.window.add_controller(keys);

    let send = queue.clone();
    let target = canvas.downgrade();
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    scroll.connect_scroll(move |control, dx, dy| {
        use gdk::ModifierType as Mod;
        let mods = control.current_event_state();
        let dy = dy as f32;
        let action = if dy == 0. {
            if !preview || dx == 0. {
                return Propagation::Proceed;
            }
            Action::Pan(-dx as f32 * 60., 0.)
        } else if !preview {
            Action::Scroll(dy * 70.)
        } else if mods.contains(Mod::CONTROL_MASK) {
            let factor = 1.2_f32.powf(-dy);
            let pointer = control.current_event().and_then(|event| event.position());
            match target
                .upgrade()
                .and_then(|canvas| pointer_position(&canvas, pointer))
            {
                Some(point) => Action::ZoomAt(factor, point),
                None => Action::Zoom(factor),
            }
        } else if mods.contains(Mod::SHIFT_MASK) {
            Action::Pan(-dy * 60., 0.)
        } else if mods
            .intersects(Mod::ALT_MASK | Mod::SUPER_MASK | Mod::HYPER_MASK | Mod::META_MASK)
        {
            Action::Pan(0., -dy * 60.)
        } else {
            Action::Wheel(dy * 60.)
        };
        send.action(action);
        Propagation::Stop
    });
    canvas.add_controller(scroll);

    let send = queue.clone();
    let clicks = gtk::GestureClick::new();
    clicks.set_button(0);
    clicks.connect_pressed(move |gesture, count, x, y| {
        let Some(canvas) = gesture.widget().and_downcast::<super::Canvas>() else {
            return;
        };
        canvas.grab_focus();
        let button = gesture.current_button();
        match button {
            1 if !preview && canvas.in_scrollbar(x) => {}
            1 if !preview => send.action(match canvas.hit(x, y) {
                Some(i) if count == 2 => Action::Preview(i),
                index => Action::Select(index),
            }),
            1 if count == 2 => send.action(Action::ToggleFit([x as f32, y as f32])),
            3 => {
                let menu = if preview {
                    Menu::Context
                } else if let Some(i) = canvas.hit(x, y) {
                    send.action(Action::SelectContext(i));
                    Menu::Context
                } else {
                    Menu::Background
                };
                send.send(Event::Context(preview, menu, x as i32, y as i32));
            }
            8 if preview => send.action(Action::Previous),
            9 if preview => send.action(Action::Next),
            _ => {}
        }
    });
    canvas.add_controller(clicks);
    if preview {
        let send = queue.clone();
        let drag = gtk::GestureDrag::new();
        let last = Rc::new(Cell::new((0., 0.)));
        let start = last.clone();
        drag.connect_drag_update(move |_, x, y| {
            let (lx, ly) = last.replace((x, y));
            send.action(Action::Pan((x - lx) as f32, (y - ly) as f32));
        });
        drag.connect_drag_begin(move |_, _, _| {
            start.set((0., 0.));
        });
        canvas.add_controller(drag);
        let zoom = gtk::GestureZoom::new();
        let scale = Rc::new(Cell::new(1.));
        let start = scale.clone();
        zoom.connect_begin(move |_, _| start.set(1.));
        let send = queue.clone();
        zoom.connect_scale_changed(move |gesture, value| {
            if let Some((x, y)) = gesture.bounding_box_center() {
                let factor = value / scale.replace(value);
                send.action(Action::ZoomAt(factor as f32, [x as f32, y as f32]));
            }
        });
        canvas.add_controller(zoom);

        let motion = gtk::EventControllerMotion::new();
        let send = queue.clone();
        motion.connect_motion(move |_, _, y| {
            send.send(Event::Motion(y as f32));
        });
        screen.window.add_controller(motion);
    } else {
        connect_gallery(screen, queue);
    }
}

fn connect_gallery(screen: &Screen, queue: &Queue) {
    screen.canvas.set_has_tooltip(true);
    let drag = gtk::GestureDrag::new();
    let active = Rc::new(Cell::new(None));
    let start = active.clone();
    let send = queue.clone();
    drag.connect_drag_begin(move |gesture, x, y| {
        start.set(None);
        let Some(canvas) = gesture.widget().and_downcast::<super::Canvas>() else {
            return;
        };
        let Some(scroll) = canvas.scroll() else {
            return;
        };
        let y = y as f32;
        if canvas.in_scrollbar(x) {
            let (drag, action) = scroll.press(y);
            start.set(drag);
            if let Some(action) = action {
                send.action(action);
            }
        } else if canvas.hit(x, y.into()).is_none() {
            start.set(Some(scroll.pan(y)));
        }
    });
    let send = queue.clone();
    drag.connect_drag_update(move |gesture, _, dy| {
        if let (Some(drag), Some((_, y))) = (active.get(), gesture.start_point()) {
            send.action(drag.action((y + dy) as f32));
        }
    });
    screen.canvas.add_controller(drag);

    let send = queue.clone();
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    drop.set_types(&[gdk::FileList::static_type(), gio::File::static_type()]);
    drop.connect_drop(move |_, value, _, _| {
        let files = match value.get::<gdk::FileList>() {
            Ok(list) => list.files(),
            Err(_) => value.get::<gio::File>().into_iter().collect(),
        };
        let path = files
            .into_iter()
            .filter_map(|file| file.path())
            .find(|path| accepts_drop(path));
        if let Some(path) = path {
            send.action(Action::Open(path));
            true
        } else {
            false
        }
    });
    screen.window.add_controller(drop);
}
