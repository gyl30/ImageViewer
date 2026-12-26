use super::{Event, Queue};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use imageviewer_core::{
    icons,
    viewer::{Action, Command, Menu, Tool, Viewer},
};

#[derive(Default)]
pub struct Bar {
    pub root: gtk::Box,
    pub recent: gtk::MenuButton,
    more: gtk::MenuButton,
    options: gtk::MenuButton,
    tools: Vec<Tool>,
    menus: Vec<(Menu, Vec<Tool>)>,
    dark: bool,
    textures: icons::Cache<gdk::MemoryTexture>,
}

fn image(
    textures: &icons::Cache<gdk::MemoryTexture>,
    svg: &'static [u8],
    dark: bool,
) -> gtk::Image {
    let size = icons::SIZE as i32;
    let texture = textures.get(svg, dark, |bytes| {
        gdk::MemoryTexture::new(
            size,
            size,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(bytes),
            size as usize * 4,
        )
    });
    let icon = gtk::Image::from_paintable(Some(&texture));
    icon.set_pixel_size(20);
    icon
}

fn popover(
    items: &[Tool],
    viewer: &Viewer,
    preview: bool,
    queue: &Queue,
    parent: Option<glib::WeakRef<gtk::Popover>>,
) -> gtk::Popover {
    let popup = gtk::Popover::new();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for tool in items {
        let command = tool.command.clone();
        if let Command::Show(menu) = command {
            let sub = gtk::MenuButton::builder()
                .label(&tool.label)
                .direction(gtk::ArrowType::Right)
                .build();
            sub.add_css_class("flat");
            sub.set_popover(Some(&popover(
                &viewer.menu(menu, preview, 0.),
                viewer,
                preview,
                queue,
                Some(popup.downgrade()),
            )));
            list.append(&sub);
            continue;
        }
        let button = gtk::Button::with_label(&tool.label);
        button.add_css_class("flat");
        button.set_sensitive(tool.enabled);
        if let Some(label) = button.child().and_downcast::<gtk::Label>() {
            label.set_xalign(0.);
            label.set_max_width_chars(40);
            label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        }
        let weak = popup.downgrade();
        let owner = parent.clone();
        let send = queue.clone();
        button.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.popdown();
            }
            if let Some(p) = owner.as_ref().and_then(|p| p.upgrade()) {
                p.popdown();
            }
            match &command {
                Command::Run(action) => send.action(action.clone()),
                Command::Copy => send.send(Event::Copy(preview)),
                _ => {}
            }
        });
        list.append(&button);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .min_content_width(190)
        .propagate_natural_height(true)
        .max_content_height(440)
        .build();
    popup.set_child(Some(&scroll));
    popup
}

pub fn context(
    canvas: &super::Canvas,
    x: i32,
    y: i32,
    viewer: &Viewer,
    preview: bool,
    queue: &Queue,
) {
    let items = viewer.menu(Menu::Context, preview, canvas.width() as f32);
    let menu = popover(&items, viewer, preview, queue, None);
    menu.set_parent(canvas);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    menu.connect_closed(|p| p.unparent());
    menu.popup();
}

pub fn install_style() {
    if let Some(display) = gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(".imageviewer-tools > button, .imageviewer-tools > menubutton > button { min-width: 20px; padding: 5px 7px; }");
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

impl Bar {
    pub fn new() -> Self {
        let bar = Self {
            root: gtk::Box::new(gtk::Orientation::Horizontal, 2),
            ..Default::default()
        };
        bar.root.add_css_class("toolbar");
        bar.root.add_css_class("imageviewer-tools");
        bar
    }

    pub fn update(&mut self, viewer: &Viewer, preview: bool, width: f32, queue: &Queue) {
        let tools = viewer.toolbar(preview, width);
        let menus: Vec<_> = tools
            .iter()
            .filter_map(|tool| match tool.command {
                Command::Show(m) => Some((m, viewer.menu(m, preview, width))),
                _ => None,
            })
            .collect();
        if self.tools == tools && self.dark == viewer.dark() && self.menus == menus {
            return;
        }
        let rebuild = self.tools != tools || self.dark != viewer.dark();
        if rebuild {
            while let Some(child) = self.root.first_child() {
                self.root.remove(&child);
            }
        }
        for (m, items) in &menus {
            let button = match m {
                Menu::More => &self.more,
                Menu::Recent => &self.recent,
                _ => &self.options,
            };
            if !self
                .menus
                .iter()
                .any(|(old, entries)| old == m && entries == items)
            {
                button.set_popover(Some(&popover(items, viewer, preview, queue, None)));
            }
        }
        if rebuild {
            for tool in &tools {
                match &tool.command {
                    Command::Label => self.root.append(&gtk::Label::new(Some(&tool.label))),
                    Command::Run(action) => {
                        let button = gtk::Button::new();
                        if let Some(svg) = tool.icon {
                            button.set_child(Some(&image(&self.textures, svg, viewer.dark())));
                            button.set_tooltip_text(Some(&tool.label));
                            button
                                .update_property(&[gtk::accessible::Property::Label(&tool.label)]);
                        } else {
                            button.set_label(&tool.label);
                        }
                        button.add_css_class(if *action == Action::Folder {
                            "suggested-action"
                        } else {
                            "flat"
                        });
                        button.set_sensitive(tool.enabled);
                        let send = queue.clone();
                        let action = action.clone();
                        button.connect_clicked(move |_| send.action(action.clone()));
                        self.root.append(&button);
                    }
                    Command::Show(m) => {
                        let menu = match m {
                            Menu::Recent => self.recent.clone(),
                            Menu::More => self.more.clone(),
                            _ => self.options.clone(),
                        };
                        if *m == Menu::More {
                            let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                            space.set_hexpand(true);
                            self.root.append(&space);
                        }
                        if let Some(svg) = tool.icon {
                            menu.set_child(Some(&image(&self.textures, svg, viewer.dark())));
                            menu.set_tooltip_text(Some(&tool.label));
                            menu.update_property(&[gtk::accessible::Property::Label(&tool.label)]);
                        } else {
                            menu.set_label(&tool.label);
                        }
                        menu.add_css_class("flat");
                        self.root.append(&menu);
                    }
                    Command::Copy => unreachable!(),
                }
            }
        }
        self.tools = tools;
        self.menus = menus;
        self.dark = viewer.dark();
    }
}
