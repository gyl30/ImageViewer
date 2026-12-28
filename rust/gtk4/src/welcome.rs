use super::toolbar;
use gtk4::{self as gtk, prelude::*};
use imageviewer_core::{icons, theme, viewer::Viewer};

pub struct Welcome {
    pub root: gtk::Box,
    title: gtk::Label,
    hint: gtk::Label,
    image: gtk::Image,
    theme: Option<theme::Theme>,
    icons: icons::Cache<gtk::gdk::MemoryTexture>,
}

impl Welcome {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::Center);
        let title = gtk::Label::new(None);
        title.add_css_class("title-2");
        let hint = gtk::Label::new(Some(theme::OPEN_HINT));
        hint.add_css_class("hint");
        let image = gtk::Image::new();
        image.set_pixel_size(42);
        root.append(&image);
        root.append(&title);
        root.append(&hint);
        root.set_can_target(false);
        Self {
            root,
            title,
            hint,
            image,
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
        self.hint.set_visible(welcome.is_some());
        self.image.set_visible(welcome.is_some());
        if let Some(title) = welcome {
            self.title.set_text(title);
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
