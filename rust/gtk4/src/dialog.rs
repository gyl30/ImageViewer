use gtk4::{self as gtk, prelude::*};
use imageviewer_core::viewer::Dialog;

pub async fn show(parent: &gtk::ApplicationWindow, prompt: &Dialog) -> bool {
    let dialog = gtk::Dialog::builder()
        .title(if prompt.rows().is_some() {
            "快捷键"
        } else {
            prompt.title()
        })
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .resizable(false)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_margin_bottom(16);
    if let Some(rows) = prompt.rows() {
        let table = gtk::Grid::builder()
            .row_spacing(8)
            .column_spacing(24)
            .build();
        let header = gtk::Label::new(Some(prompt.title()));
        header.set_xalign(0.);
        header.add_css_class("heading");
        table.attach(&header, 0, 0, 2, 1);
        for (row, (action, keys)) in rows.enumerate() {
            for (col, text) in [action, keys].into_iter().enumerate() {
                let label = gtk::Label::new(Some(text));
                label.set_xalign(0.);
                table.attach(&label, col as i32, row as i32 + 1, 1, 1);
            }
        }
        content.append(&table);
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
        if !alternate {
            dialog.set_default_response(response);
            button.grab_focus();
        }
    }
    let response = dialog.run_future().await;
    dialog.close();
    response == gtk::ResponseType::Accept
}
