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
    connect_resize(screen.window.upcast_ref());
    let preview = screen.preview;
    let canvas = &screen.canvas;
    let send = queue.clone();
    let keys = gtk::EventControllerKey::new();
    let context = gtk::GestureClick::new();
    context.set_button(3);
    context.set_propagation_phase(gtk::PropagationPhase::Capture);
    let sender = queue.clone();
    context.connect_pressed(move |gesture, _, x, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let menu = if preview {
            Menu::Context
        } else {
            Menu::Background
        };
        sender.send(Event::Context(preview, menu, x as i32, 0));
    });
    screen.toolbar.root.add_controller(context);
    let target = canvas.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(name) = key.name() else {
            return Propagation::Proceed;
        };
        let ctrl = mods.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::META_MASK);
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        let alt = mods.contains(gdk::ModifierType::ALT_MASK);
        if let Some(menu) = Menu::shortcut(&name, ctrl, shift, alt, preview) {
            send.send(Event::KeyboardMenu(preview, menu));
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
        if ctrl && !shift && !alt && name.eq_ignore_ascii_case("c") {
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

// 去掉系统窗框后仍由窗口管理器执行缩放，窗口内缘保留与 Qt 一致的 5px 命中区。
pub fn connect_resize(window: &gtk::Window) {
    fn edge(window: &gtk::Window, x: f64, y: f64) -> Option<(gdk::SurfaceEdge, &'static str)> {
        use gdk::SurfaceEdge::*;
        if window.is_fullscreen() || window.is_maximized() || !window.is_resizable() {
            return None;
        }
        let side = |pos: f64, size: i32| {
            if pos < 5. {
                -1
            } else if pos >= f64::from(size) - 5. {
                1
            } else {
                0
            }
        };
        match (side(x, window.width()), side(y, window.height())) {
            (-1, -1) => Some((NorthWest, "nw-resize")),
            (0, -1) => Some((North, "n-resize")),
            (1, -1) => Some((NorthEast, "ne-resize")),
            (-1, 0) => Some((West, "w-resize")),
            (1, 0) => Some((East, "e-resize")),
            (-1, 1) => Some((SouthWest, "sw-resize")),
            (0, 1) => Some((South, "s-resize")),
            (1, 1) => Some((SouthEast, "se-resize")),
            _ => None,
        }
    }
    let motion = gtk::EventControllerMotion::new();
    motion.set_propagation_phase(gtk::PropagationPhase::Capture);
    motion.connect_motion(|controller, x, y| {
        if let Some(window) = controller.widget().and_downcast::<gtk::Window>()
            && !window.is_fullscreen()
        {
            window.set_cursor_from_name(edge(&window, x, y).map(|(_, name)| name));
        }
    });
    window.add_controller(motion);
    let press = gtk::GestureClick::new();
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    press.connect_pressed(|gesture, _, x, y| {
        if let Some(window) = gesture.widget().and_downcast::<gtk::Window>()
            && let Some((edge, _)) = edge(&window, x, y)
            && let Some(surface) = window.surface().and_downcast::<gdk::Toplevel>()
        {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            surface.begin_resize(
                edge,
                gesture.current_event_device().as_ref(),
                1,
                x,
                y,
                gesture.current_event_time(),
            );
        }
    });
    window.add_controller(press);
}
