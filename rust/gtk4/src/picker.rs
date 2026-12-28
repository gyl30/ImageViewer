use async_channel::{Receiver, Sender};
use gtk4::{self as gtk, glib, prelude::*};
use imageviewer_core::{
    picker::{Pick, Picker},
    viewer::{Action, Dialog, Viewer},
};

enum Input {
    Action(Action),
    Key(String),
}

fn events(dialog: &gtk::Dialog) -> (Sender<Input>, Receiver<Input>) {
    let (tx, rx) = async_channel::unbounded();
    let send = tx.clone();
    dialog.connect_response(move |_, response| {
        let _ = send.try_send(Input::Action(Action::Respond(
            response == gtk::ResponseType::Accept,
        )));
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let send = tx.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(name) = key.name() else {
            return glib::Propagation::Proceed;
        };
        let name = name.to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "left"
                | "right"
                | "up"
                | "down"
                | "home"
                | "end"
                | "page_up"
                | "page_down"
                | "backspace"
                | "return"
                | "kp_enter"
                | "escape"
        ) {
            let _ = send.try_send(Input::Key(name));
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    dialog.add_controller(keys);
    (tx, rx)
}

type Button = (Pick, gtk::Button, gtk::Label);

fn update_list(
    picker: &Picker,
    buttons: &mut Vec<Button>,
    nav: &gtk::Box,
    rows: &gtk::Box,
    tx: &Sender<Input>,
) {
    let items = picker
        .navigation()
        .into_iter()
        .chain(picker.rows())
        .collect::<Vec<_>>();
    // 保留未改变的按钮，避免第一次点击后的重新布局吞掉双击。
    if buttons
        .iter()
        .map(|(action, _, _)| *action)
        .ne(items.iter().map(|item| item.action))
    {
        for list in [nav, rows] {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
        }
        buttons.clear();
        for item in &items {
            let action = item.action;
            let row = matches!(action, Pick::Click(_));
            let label = gtk::Label::builder()
                .xalign(if row { 0. } else { 0.5 })
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            let button = gtk::Button::builder().child(&label).hexpand(row).build();
            button.add_css_class("picker");
            let send = tx.clone();
            button.connect_clicked(move |_| {
                let _ = send.try_send(Input::Action(Action::Pick(action)));
            });
            if row {
                rows.append(&button);
            } else {
                nav.append(&button);
            }
            buttons.push((action, button, label));
        }
    }
    for (item, (_, button, label)) in items.iter().zip(buttons.iter()) {
        label.set_text(&item.label);
        if item.selected {
            button.add_css_class("selected");
            if matches!(item.action, Pick::Click(_)) {
                button.grab_focus();
            }
        } else {
            button.remove_css_class("selected");
        }
    }
}

pub async fn choose(
    parent: &gtk::ApplicationWindow,
    viewer: &mut Viewer,
    style: &super::style::LiveTheme,
) {
    let Some(prompt) = viewer.dialog() else {
        return;
    };
    let dialog = super::dialog::frame(parent, prompt, viewer.theme());
    dialog.set_default_size(580, 470);
    super::input::connect_resize(dialog.upcast_ref());
    let content = dialog.content_area();
    content.set_spacing(6);
    let heading = gtk::Label::builder()
        .xalign(0.)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .build();
    let nav = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let rows = gtk::Box::new(gtk::Orientation::Vertical, 1);
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&rows)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    content.append(&heading);
    content.append(&nav);
    content.append(&scroll);

    let (tx, rx) = events(&dialog);
    let accept = dialog
        .add_button("打开", gtk::ResponseType::Accept)
        .downcast::<gtk::Button>()
        .unwrap();
    dialog.add_button("取消", gtk::ResponseType::Cancel);
    let mut buttons = Vec::new();
    dialog.present();
    while let Some(picker) = viewer.dialog().and_then(Dialog::picker) {
        heading.set_text(&picker.heading());
        update_list(picker, &mut buttons, &nav, &rows, &tx);
        let label = picker.buttons().iter().find(|b| b.0);
        accept.set_sensitive(label.is_some());
        accept.set_label(label.map_or("打开", |b| b.1));
        let input = if picker.busy() {
            glib::timeout_future(std::time::Duration::from_millis(16)).await;
            viewer.poll_picker();
            rx.try_recv().ok()
        } else {
            style
                .wait(viewer, rx.recv(), |theme| {
                    super::dialog::update_title(&dialog, theme)
                })
                .await
                .ok()
        };
        match input {
            Some(Input::Action(a)) => viewer.dispatch(a),
            Some(Input::Key(key)) => {
                viewer.dialog_key(false, &key);
            }
            None => {}
        }
    }
    dialog.close();
}
