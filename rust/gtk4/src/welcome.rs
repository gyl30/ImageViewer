use super::{Queue, toolbar};
use gtk4::{self as gtk, prelude::*};
use imageviewer_core::{
    icons, theme,
    viewer::{Action, Viewer},
};

pub struct Welcome {
    pub root: gtk::Box,
    title: gtk::Label,
    hint: gtk::Label,
    image: gtk::Image,
    open: gtk::Button,
    theme: Option<theme::Theme>,
    icons: icons::Cache<gtk::gdk::MemoryTexture>,
}

impl Welcome {
    pub fn new(queue: &Queue) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::Center);
        let title = gtk::Label::new(None);
        title.add_css_class("title-2");
        let hint = gtk::Label::new(Some(theme::FORMATS_HINT));
        hint.add_css_class("hint");
        let image = gtk::Image::new();
        image.set_pixel_size(42);
        let open = gtk::Button::new();
        open.set_halign(gtk::Align::Center);
        open.add_css_class("suggested-action");
        let send = queue.clone();
        open.connect_clicked(move |_| send.action(Action::Choose));
        root.append(&image);
        root.append(&title);
        root.append(&hint);
        root.append(&open);
        Self {
            root,
            title,
            hint,
            image,
            open,
            theme: None,
            icons: Default::default(),
        }
    }

    pub fn update(&mut self, v: &Viewer, preview: bool, empty: bool) {
        self.root.set_visible(empty);
        if !empty {
            return;
        }
        let welcome = v.welcome().filter(|_| !preview);
        self.root.set_can_target(welcome.is_some());
        self.hint.set_visible(welcome.is_some());
        self.image.set_visible(welcome.is_some());
        self.open.set_visible(welcome.is_some());
        if let Some((title, button)) = welcome {
            self.title.set_text(title);
            self.open.set_label(button);
            if self.theme != Some(v.theme()) {
                let icon = toolbar::image(&self.icons, icons::IMAGE, v.theme());
                self.image.set_paintable(icon.paintable().as_ref());
                self.theme = Some(v.theme());
            }
        } else {
            self.title.set_text(&if preview {
                v.preview_message()
            } else {
                v.status(false)
            });
        }
    }
}
