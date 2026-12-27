use super::{Event, Queue, Screen};
use gtk4::{self as gtk, gdk, gio, glib::Propagation, prelude::*};
use imageviewer_core::viewer::{Action, Menu};
use std::cell::Cell;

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
            send.send(Event::Copy(preview));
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
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll(move |control, _, dy| {
        let action = if !preview {
            Action::Scroll(dy as f32 * 70.)
        } else if control
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK)
        {
            Action::Zoom(1.2f32.powf(-dy as f32))
        } else {
            Action::Wheel(dy as f32 * 70.)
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
            1 if !preview => send.action(match canvas.hit(x, y) {
                Some(i) if count == 2 => Action::Preview(i),
                index => Action::Select(index),
            }),
            1 if count == 2 => send.action(Action::ToggleFit),
            3 => {
                let menu = if preview {
                    Menu::Context
                } else if let Some(i) = canvas.hit(x, y) {
                    send.action(Action::Select(Some(i)));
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
        let last = std::rc::Rc::new(Cell::new((0., 0.)));
        let start = last.clone();
        drag.connect_drag_update(move |_, x, y| {
            let (lx, ly) = last.replace((x, y));
            send.action(Action::Pan((x - lx) as f32, (y - ly) as f32));
        });
        drag.connect_drag_begin(move |_, _, _| {
            start.set((0., 0.));
        });
        canvas.add_controller(drag);
        let motion = gtk::EventControllerMotion::new();
        let send = queue.clone();
        motion.connect_motion(move |_, _, y| {
            send.send(Event::Motion(y as f32));
        });
        screen.window.add_controller(motion);
    }

    let send = queue.clone();
    let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
    drop.connect_drop(move |_, value, _, _| {
        if let Some(path) = value.get::<gio::File>().ok().and_then(|file| file.path()) {
            send.action(Action::Open(path));
            true
        } else {
            false
        }
    });
    screen.window.add_controller(drop);
}
