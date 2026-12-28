use gtk4::{self as gtk, gdk, prelude::*};
use imageviewer_core::{
    theme::Theme,
    viewer::{
        Dialog, Viewer,
        shortcuts::{Panel, Row},
    },
};
use std::{cell::Cell, rc::Rc};

fn shortcuts(
    rows: impl Iterator<Item = Row>,
    dialog: &gtk::Overlay,
    done: async_channel::Sender<()>,
) -> gtk::ScrolledWindow {
    use imageviewer_core::viewer::shortcuts::{grouped, keycaps};
    let table = gtk::Box::new(gtk::Orientation::Vertical, 0);
    table.add_css_class("shortcuts");
    for (i, (first, (scope, action, keys))) in grouped(rows).enumerate() {
        if first {
            let heading = gtk::Label::new(Some(scope));
            heading.set_xalign(0.);
            heading.add_css_class("header");
            table.append(&heading);
        }
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        line.add_css_class("binding");
        if i % 2 == 1 {
            line.add_css_class("alternate");
        }
        line.append(
            &gtk::Label::builder()
                .label(action)
                .xalign(0.)
                .hexpand(true)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build(),
        );
        for key in keycaps(keys) {
            let label = gtk::Label::new(Some(key));
            label.set_valign(gtk::Align::Center);
            if scope != "鼠标操作" {
                label.add_css_class("keycap");
            }
            line.append(&label);
        }
        table.append(&line);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&table)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    let keys = gtk::EventControllerKey::new();
    let adj = scroll.vadjustment();
    keys.connect_key_pressed(move |_, key, _, _| {
        let y = adj.value();
        let pos = match key {
            gdk::Key::Home => 0.,
            gdk::Key::End => adj.upper(),
            gdk::Key::Down => y + 28.,
            gdk::Key::Up => y - 28.,
            gdk::Key::Page_Down => y + adj.page_size(),
            gdk::Key::Page_Up => y - adj.page_size(),
            gdk::Key::Escape | gdk::Key::Return | gdk::Key::KP_Enter => {
                let _ = done.try_send(());
                return gtk::glib::Propagation::Stop;
            }
            gdk::Key::space | gdk::Key::Tab | gdk::Key::ISO_Left_Tab => {
                return gtk::glib::Propagation::Proceed;
            }
            _ => return gtk::glib::Propagation::Stop,
        };
        adj.set_value(pos);
        gtk::glib::Propagation::Stop
    });
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    dialog.add_controller(keys);
    scroll
}

fn title_bar(caption: &str, theme: Theme, controls: &gtk::Box) -> gtk::Box {
    let title = gtk::Label::new(Some(caption));
    title.add_css_class("heading");
    title.set_hexpand(true);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("toolbar");
    if theme == Theme::Mac {
        bar.append(controls);
        bar.append(&title);
        title.set_margin_end(18);
    } else {
        title.set_xalign(0.);
        bar.append(&title);
        bar.append(controls);
    }
    bar
}

fn enable_resize(layer: &gtk::Overlay) {
    let panel = Rc::new(Cell::new(Panel::default()));
    let bounds = {
        let panel = panel.clone();
        move |layer: &gtk::Widget| {
            panel
                .get()
                .bounds([layer.width() as f32, layer.height() as f32])
        }
    };
    let geometry = bounds.clone();
    layer.connect_get_child_position(move |layer, _| {
        let b = geometry(layer.upcast_ref());
        Some(gdk::Rectangle::new(
            b.x as i32,
            b.y as i32,
            b.width as i32,
            b.height as i32,
        ))
    });
    let pointer = gtk::EventControllerMotion::new();
    let geometry = bounds.clone();
    pointer.connect_motion(move |motion, x, y| {
        if let Some(layer) = motion.widget() {
            layer.set_cursor_from_name(match geometry(&layer).hit(x as f32, y as f32) {
                Some([0, _]) => Some("ns-resize"),
                Some([_, 0]) => Some("ew-resize"),
                Some([x, y]) if x == y => Some("nwse-resize"),
                Some(_) => Some("nesw-resize"),
                None => None,
            });
        }
    });
    layer.add_controller(pointer);
    let drag = gtk::GestureDrag::new();
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let initial = Rc::new(Cell::new(None));
    let start = initial.clone();
    drag.connect_drag_begin(move |drag, x, y| {
        let Some(layer) = drag.widget() else { return };
        let b = bounds(&layer);
        start.set(b.hit(x as f32, y as f32).map(|edge| (edge, b)));
        drag.set_state(if start.get().is_some() {
            gtk::EventSequenceState::Claimed
        } else {
            gtk::EventSequenceState::Denied
        });
    });
    drag.connect_drag_update(move |drag, dx, dy| {
        if let Some((edge, b)) = initial.get()
            && let Some(layer) = drag.widget()
        {
            panel.set(b.resize(
                edge,
                [dx as f32, dy as f32],
                [layer.width() as f32, layer.height() as f32],
            ));
            layer.queue_allocate();
        }
    });
    layer.add_controller(drag);
}

pub(super) async fn show_shortcuts(
    screen: &super::Screen,
    rows: impl Iterator<Item = Row>,
    viewer: &mut Viewer,
    style: &super::style::LiveTheme,
) {
    let (done, receive) = async_channel::bounded(1);
    let layer = gtk::Overlay::new();
    layer.add_css_class("scrim");
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    panel.add_css_class("shortcut-panel");
    panel.set_accessible_role(gtk::AccessibleRole::Dialog);
    panel.update_property(&[gtk::accessible::Property::Label("快捷键")]);
    let header = gtk::Box::new(gtk::Orientation::Vertical, 0);
    panel.append(&header);
    let close_button = |button: &gtk::Button| {
        let tx = done.clone();
        button.connect_clicked(move |_| {
            let _ = tx.try_send(());
        });
    };
    let update_header = |theme| {
        if let Some(previous) = header.first_child() {
            header.remove(&previous);
        }
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        controls.add_css_class("controls");
        controls.set_valign(gtk::Align::Center);
        let exit = super::toolbar::window_button(
            &Default::default(),
            theme,
            "close",
            "关闭",
            imageviewer_core::icons::CLOSE,
        );
        exit.set_focusable(false);
        controls.append(&exit);
        close_button(&exit);
        header.append(&title_bar("快捷键", theme, &controls));
    };
    update_header(viewer.theme());
    let scroll = shortcuts(rows, &layer, done.clone());
    scroll.set_margin_start(12);
    scroll.set_margin_end(12);
    panel.append(&scroll);
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    footer.set_halign(gtk::Align::End);
    footer.add_css_class("dialog-action-area");
    let close = gtk::Button::with_label("关闭");
    close_button(&close);
    footer.append(&close);
    enable_resize(&layer);
    panel.append(&footer);
    layer.add_overlay(&panel);
    let focus = gtk::prelude::GtkWindowExt::focus(&screen.window);
    let content = screen.root.child().unwrap();
    content.set_sensitive(false);
    let tx = done.clone();
    let handler = screen.window.connect_close_request(move |_| {
        let _ = tx.try_send(());
        gtk::glib::Propagation::Stop
    });
    screen.root.add_overlay(&layer);
    close.grab_focus();
    let _ = style.wait(viewer, receive.recv(), update_header).await;
    screen.window.disconnect(handler);
    screen.root.remove_overlay(&layer);
    content.set_sensitive(true);
    if let Some(widget) = focus {
        widget.grab_focus();
    }
}

pub(super) fn frame(parent: &gtk::ApplicationWindow, prompt: &Dialog, theme: Theme) -> gtk::Dialog {
    let dialog = gtk::Dialog::builder()
        .title(prompt.title())
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .resizable(prompt.picker().is_some())
        .build();
    dialog.set_titlebar(Some(&gtk::WindowHandle::new()));
    update_title(&dialog, theme);
    let content = dialog.content_area();
    content.set_margin_top(8);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_margin_bottom(8);
    dialog
}

pub(super) fn update_title(dialog: &gtk::Dialog, theme: Theme) {
    let controls =
        super::toolbar::window_controls(dialog.upcast_ref(), theme, &Default::default(), true);
    if let Some(handle) = dialog.titlebar().and_downcast::<gtk::WindowHandle>() {
        handle.set_child(Some(&title_bar(
            &dialog.title().unwrap_or_default(),
            theme,
            &controls,
        )));
    }
}

pub async fn show(
    parent: &gtk::ApplicationWindow,
    viewer: &mut Viewer,
    style: &super::style::LiveTheme,
) -> (bool, Option<String>) {
    let Some(prompt) = viewer.dialog() else {
        return (false, None);
    };
    let dialog = frame(parent, prompt, viewer.theme());
    let content = dialog.content_area();
    let mut interval = None;
    if let Some(seconds) = prompt.interval_input() {
        let input = gtk::Entry::builder()
            .text(seconds)
            .activates_default(true)
            .input_purpose(gtk::InputPurpose::Number)
            .build();
        content.append(&gtk::Label::new(Some("每张图片显示的秒数（0.1 至 60）")));
        content.append(&input);
        interval = Some(input);
    } else {
        let label = gtk::Label::builder()
            .label(prompt.body())
            .wrap(true)
            .max_width_chars(48)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();
        content.append(&label);
    }
    for &(alternate, label) in prompt.buttons() {
        let response = if alternate {
            gtk::ResponseType::Accept
        } else {
            gtk::ResponseType::Cancel
        };
        let button = dialog.add_button(label, response);
        if alternate == interval.is_some() {
            dialog.set_default_response(response);
            button.grab_focus();
        }
    }
    if let Some(input) = &interval {
        input.grab_focus();
        input.select_region(0, -1);
    }
    let response = style
        .wait(viewer, dialog.run_future(), |theme| {
            update_title(&dialog, theme)
        })
        .await;
    let seconds = interval.map(|input| input.text().to_string());
    dialog.close();
    (response == gtk::ResponseType::Accept, seconds)
}
