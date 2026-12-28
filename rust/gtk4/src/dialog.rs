use gtk4::{self as gtk, gdk, prelude::*};
use imageviewer_core::{theme::Theme, viewer::Dialog};

fn shortcuts(
    rows: impl Iterator<Item = (&'static str, &'static str, &'static str)>,
    dialog: &gtk::Dialog,
) -> gtk::ScrolledWindow {
    let table = gtk::Grid::new();
    table.add_css_class("shortcuts");
    let mut last = "";
    for (row, (scope, action, keys)) in std::iter::once(("范围", "操作", "快捷键"))
        .chain(rows)
        .enumerate()
    {
        let section = if scope == last { "" } else { scope };
        last = scope;
        for (col, text) in [section, action, keys].into_iter().enumerate() {
            let label = gtk::Label::builder()
                .label(text)
                .xalign(0.)
                .hexpand(col != 0)
                .wrap(col != 0)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build();
            if row == 0 {
                label.add_css_class("header");
            } else if col == 0 {
                label.add_css_class("scope");
            } else if row % 2 == 0 {
                label.add_css_class("alternate");
            }
            table.attach(&label, col as i32, row as i32, 1, 1);
        }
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
            _ => return gtk::glib::Propagation::Proceed,
        };
        adj.set_value(pos);
        gtk::glib::Propagation::Stop
    });
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    dialog.add_controller(keys);
    scroll
}

pub(super) fn frame(parent: &gtk::ApplicationWindow, prompt: &Dialog, theme: Theme) -> gtk::Dialog {
    let dialog = gtk::Dialog::builder()
        .title(prompt.title())
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .resizable(prompt.rows().is_some() || prompt.picker().is_some())
        .build();
    let title = gtk::Label::new(Some(prompt.title()));
    title.add_css_class("heading");
    title.set_hexpand(true);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("toolbar");
    let controls =
        super::toolbar::window_controls(dialog.upcast_ref(), theme, &Default::default(), true);
    if theme == Theme::Mac {
        bar.append(&controls);
        bar.append(&title);
        title.set_margin_end(18);
    } else {
        title.set_xalign(0.);
        bar.append(&title);
        bar.append(&controls);
    }
    let handle = gtk::WindowHandle::new();
    handle.set_child(Some(&bar));
    dialog.set_titlebar(Some(&handle));
    let content = dialog.content_area();
    content.set_margin_top(8);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_margin_bottom(8);
    dialog
}

pub async fn show(
    parent: &gtk::ApplicationWindow,
    prompt: &Dialog,
    theme: Theme,
) -> (bool, Option<String>) {
    let dialog = frame(parent, prompt, theme);
    let content = dialog.content_area();
    let mut interval = None;
    if let Some(rows) = prompt.rows() {
        super::input::connect_resize(dialog.upcast_ref());
        let height = rows.count() as i32 * 28 + 134;
        let display = WidgetExt::display(parent);
        let bounds = parent
            .surface()
            .and_then(|s| display.monitor_at_surface(&s))
            .map(|m| m.geometry());
        dialog.set_default_size(
            bounds.map_or(600, |b| 600.min(b.width() * 9 / 10)),
            bounds.map_or(height, |b| height.min(b.height() * 9 / 10)),
        );
        content.append(&shortcuts(prompt.rows().unwrap(), &dialog));
    } else if let Some(seconds) = prompt.interval_input() {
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
    let response = dialog.run_future().await;
    let seconds = interval.map(|input| input.text().to_string());
    dialog.close();
    (response == gtk::ResponseType::Accept, seconds)
}
