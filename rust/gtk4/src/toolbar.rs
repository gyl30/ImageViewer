use super::{Event, Queue};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use imageviewer_core::{
    icons,
    viewer::{Action, Command, Menu, Tool, Viewer, focus_index},
};

#[derive(Default)]
pub struct Bar {
    pub root: gtk::Box,
    pub recent: gtk::MenuButton,
    more: gtk::MenuButton,
    options: gtk::MenuButton,
    tools: Vec<(Tool, gtk::Widget)>,
    menus: Vec<(Menu, Vec<Tool>)>,
    dark: bool,
    textures: icons::Cache<gdk::MemoryTexture>,
}

pub fn image(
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
    let mut recent = Vec::new();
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
                parent.clone().or_else(|| Some(popup.downgrade())),
            )));
            list.append(&sub);
            continue;
        }
        let button = gtk::Button::with_label(&tool.label);
        button.add_css_class("flat");
        button.set_sensitive(tool.enabled);
        if matches!(command, Command::Run(Action::Open(_))) {
            recent.push(button.downgrade());
        }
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
                Command::Copy(path) => send.send(Event::Copy(preview, path.clone())),
                _ => {}
            }
        });
        list.append(&button);
    }
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |controller, key, _, mods| {
        if key == gdk::Key::Escape
            && let Some(menu) = controller.widget()
        {
            menu.set_visible(false);
            return glib::Propagation::Stop;
        }
        if !mods.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::META_MASK,
        ) && let Some(digit @ 1..=9) = key.to_unicode().and_then(|c| c.to_digit(10))
            && let Some(button) = recent.get(digit as usize - 1).and_then(|b| b.upgrade())
        {
            button.emit_clicked();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    popup.add_controller(keys);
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
    menu: Menu,
    queue: &Queue,
) {
    let items = viewer.menu(menu, preview, canvas.width() as f32);
    let menu = popover(&items, viewer, preview, queue, None);
    menu.set_parent(canvas);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    menu.connect_closed(|p| p.unparent());
    menu.popup();
}

impl Bar {
    pub fn new() -> Self {
        let bar = Self {
            root: gtk::Box::new(gtk::Orientation::Horizontal, 2),
            ..Default::default()
        };
        bar.root.add_css_class("toolbar");

        bar.more.set_halign(gtk::Align::End);
        bar
    }

    pub fn menu_open(&self, canvas: &super::Canvas) -> bool {
        [&self.more, &self.options]
            .iter()
            .any(|button| button.popover().is_some_and(|p| p.is_visible()))
            || canvas
                .first_child()
                .is_some_and(|w| w.is::<gtk::Popover>() && w.is_visible())
    }

    pub fn update(&mut self, viewer: &Viewer, preview: bool, width: f32, queue: &Queue) {
        if !preview && self.more.popover().is_some_and(|p| p.is_visible()) {
            return;
        }
        let tools = viewer.toolbar(preview, width);
        let menus: Vec<_> = tools
            .iter()
            .filter_map(|tool| match tool.command {
                Command::Show(m) => Some((m, viewer.menu(m, preview, width))),
                _ => None,
            })
            .collect();
        let rebuild =
            self.dark != viewer.dark() || self.tools.iter().map(|(tool, _)| tool).ne(&tools);
        if !rebuild && self.menus == menus {
            return;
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
                let menu = popover(items, viewer, preview, queue, None);
                if !preview && *m == Menu::More {
                    let send = queue.clone();
                    menu.connect_closed(move |_| send.send(Event::MenuClosed));
                }
                button.set_popover(Some(&menu));
            }
        }
        if rebuild {
            self.more.set_hexpand(preview);
            let focus = self.root.focus_child();
            let mut restore = None;
            for (tool, widget) in self.tools.drain(..) {
                if focus.as_ref() == Some(&widget) {
                    restore = focus_index(&tools, &tool.command);
                }
                self.root.remove(&widget);
            }
            for tool in tools {
                let widget: gtk::Widget = match &tool.command {
                    Command::Label => gtk::Label::new(Some(&tool.label)).upcast(),
                    Command::Run(action) => {
                        let button = gtk::Button::new();
                        if let Some(svg) = tool.icon {
                            button.set_child(Some(&image(&self.textures, svg, viewer.dark())));
                            button.set_tooltip_text(Some(&tool.label));
                            button
                                .update_property(&[gtk::accessible::Property::Label(&tool.label)]);
                        } else {
                            button.set_label(&tool.label);
                            if *action == Action::Folder {
                                button.set_tooltip_text(Some("打开文件夹  Ctrl+O"));
                            }
                        }
                        button.add_css_class("flat");
                        if *action == Action::Help(false) {
                            button.set_hexpand(true);
                            button.set_halign(gtk::Align::End);
                        }
                        button.set_sensitive(tool.enabled);
                        let send = queue.clone();
                        let action = action.clone();
                        button.connect_clicked(move |_| send.action(action.clone()));
                        button.upcast()
                    }
                    Command::Show(m) => {
                        let menu = match m {
                            Menu::Recent => self.recent.clone(),
                            Menu::More => self.more.clone(),
                            _ => self.options.clone(),
                        };
                        if let Some(svg) = tool.icon {
                            menu.set_child(Some(&image(&self.textures, svg, viewer.dark())));
                            menu.set_tooltip_text(Some(&tool.label));
                            menu.update_property(&[gtk::accessible::Property::Label(&tool.label)]);
                        } else {
                            menu.set_label(&tool.label);
                        }
                        menu.add_css_class("flat");
                        menu.upcast()
                    }
                    Command::Copy(_) => unreachable!(),
                };
                self.root.append(&widget);
                self.tools.push((tool, widget));
            }
            if let Some(i) = restore {
                self.tools[i].1.grab_focus();
            }
        }
        self.menus = menus;
        self.dark = viewer.dark();
    }
}
