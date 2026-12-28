use super::{Event, Queue};
use gtk4::{self as gtk, gdk, glib, prelude::*};
use imageviewer_core::{
    icons,
    theme::Theme,
    viewer::{Action, Command, Menu, Tool, Viewer, focus_index},
};

#[derive(Default)]
pub struct Bar {
    pub root: gtk::Box,
    controls: Option<gtk::Box>,
    tools: Vec<(Tool, gtk::Widget)>,
    menus: Vec<(Menu, Vec<Tool>)>,
    appearance: Option<(Theme, bool)>,
    textures: icons::Cache<gdk::MemoryTexture>,
}

pub fn image(
    textures: &icons::Cache<gdk::MemoryTexture>,
    svg: &'static [u8],
    theme: Theme,
) -> gtk::Image {
    let size = icons::SIZE as i32;
    let texture = textures.get(svg, theme, |bytes| {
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
    let mut selectable = Vec::new();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    for tool in items {
        if tool.separator_before {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let command = tool.command.clone();
        if let Command::Show(menu) = command {
            let sub = gtk::MenuButton::new();
            sub.set_direction(gtk::ArrowType::Right);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            row.append(
                &gtk::Label::builder()
                    .label(&tool.label)
                    .hexpand(true)
                    .xalign(0.)
                    .build(),
            );
            row.append(&gtk::Label::new(Some("›")));
            row.set_hexpand(true);
            sub.set_child(Some(&row));
            sub.update_property(&[gtk::accessible::Property::Label(&tool.label)]);
            sub.add_css_class("flat");
            sub.set_popover(Some(&popover(
                &viewer.menu(menu, preview),
                viewer,
                preview,
                queue,
                parent.clone().or_else(|| Some(popup.downgrade())),
            )));
            selectable.push(sub.upcast_ref::<gtk::Widget>().downgrade());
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
        if tool.enabled {
            selectable.push(button.upcast_ref::<gtk::Widget>().downgrade());
        }
        list.append(&button);
    }
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let nested = parent.is_some();
    let cursor = std::rc::Rc::new(std::cell::Cell::new(None::<usize>));
    let reset = cursor.clone();
    popup.connect_show(move |_| reset.set(nested.then_some(0usize)));
    keys.connect_key_pressed(move |controller, key, _, mods| {
        let current = cursor.get();
        if !selectable.is_empty() {
            let len = selectable.len();
            let index = match key {
                gdk::Key::Up => Some((current.unwrap_or(0) + len - 1) % len),
                gdk::Key::Down => Some(current.map_or(0, |i| (i + 1) % len)),
                gdk::Key::Home => Some(0),
                gdk::Key::End => Some(len - 1),
                _ => None,
            };
            if let Some(i) = index {
                cursor.set(Some(i));
                if let Some(target) = selectable[i].upgrade() {
                    target.grab_focus();
                }
                return glib::Propagation::Stop;
            }
            if matches!(key, gdk::Key::Right | gdk::Key::Return | gdk::Key::space)
                && let Some(target) = selectable[current.unwrap_or(0)].upgrade()
            {
                if let Some(menu) = target.downcast_ref::<gtk::MenuButton>() {
                    menu.popup();
                } else if key != gdk::Key::Right
                    && let Some(button) = target.downcast_ref::<gtk::Button>()
                {
                    button.emit_clicked();
                }
                return glib::Propagation::Stop;
            }
        }
        if (key == gdk::Key::Escape || (nested && key == gdk::Key::Left))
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
    popup.set_has_arrow(false);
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
    let items = viewer.menu(menu, preview);
    let menu = popover(&items, viewer, preview, queue, None);
    menu.set_parent(canvas);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    menu.connect_closed(|p| p.unparent());
    menu.popup();
}

pub fn window_button(
    textures: &icons::Cache<gdk::MemoryTexture>,
    theme: Theme,
    name: &str,
    label: &str,
    svg: &'static [u8],
) -> gtk::Button {
    let button = gtk::Button::new();
    let icon = image(textures, svg, theme);
    icon.set_pixel_size(match theme {
        Theme::Mac => 14,
        Theme::Xp => 16,
        _ => 20,
    });
    button.set_child(Some(&icon));
    button.add_css_class(name);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub fn window_controls(
    window: &gtk::Window,
    theme: Theme,
    textures: &icons::Cache<gdk::MemoryTexture>,
    dialog: bool,
) -> gtk::Box {
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    controls.set_valign(gtk::Align::Center);
    controls.add_css_class("controls");
    let button = |name, label, svg| window_button(textures, theme, name, label, svg);
    let close = button("close", "关闭", icons::CLOSE);
    close.set_focusable(!dialog);
    let weak = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(window) = weak.upgrade() {
            window.close();
        }
    });
    if !dialog {
        let minimize = button("minimize", "最小化", icons::MINIMIZE);
        let weak = window.downgrade();
        minimize.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                window.minimize();
            }
        });
        let maximize = if window.is_maximized() {
            button("maximize", "还原", icons::RESTORE)
        } else {
            button("maximize", "最大化", icons::MAXIMIZE)
        };

        let weak = window.downgrade();
        maximize.connect_clicked(move |_| {
            if let Some(window) = weak.upgrade() {
                if window.is_maximized() {
                    window.unmaximize();
                } else if !window.is_fullscreen() {
                    window.maximize();
                }
            }
        });
        controls.append(&minimize);
        controls.append(&maximize);
    }
    if theme == Theme::Mac {
        controls.prepend(&close);
    } else {
        controls.append(&close);
    }
    controls
}

impl Bar {
    pub fn new() -> Self {
        let bar = Self {
            root: gtk::Box::new(gtk::Orientation::Horizontal, 2),
            ..Default::default()
        };
        bar.root.add_css_class("toolbar");
        bar
    }

    pub fn menu_open(&self, canvas: &super::Canvas) -> bool {
        self.tools.iter().any(|(_, widget)| {
            widget
                .downcast_ref::<gtk::MenuButton>()
                .and_then(|button| button.popover())
                .is_some_and(|p| p.is_visible())
        }) || canvas
            .first_child()
            .is_some_and(|w| w.is::<gtk::Popover>() && w.is_visible())
    }

    pub fn update(
        &mut self,
        viewer: &Viewer,
        preview: bool,
        width: f32,
        queue: &Queue,
        window: &gtk::Window,
    ) {
        let theme = viewer.theme();
        let appearance = Some((theme, window.is_maximized()));
        if self.appearance != appearance {
            if let Some(old) = self.controls.take() {
                self.root.remove(&old);
            }
            self.controls = Some(window_controls(window, theme, &self.textures, false));
        }
        let controls = self.controls.as_ref().unwrap();
        let reserved = controls.measure(gtk::Orientation::Horizontal, -1).1 + 24;
        let tools = viewer.toolbar(preview, width - reserved as f32);
        let menus: Vec<_> = tools
            .iter()
            .filter_map(|tool| match tool.command {
                Command::Show(m) => Some((m, viewer.menu(m, preview))),
                _ => None,
            })
            .collect();
        if self.appearance == appearance
            && self.tools.iter().map(|(tool, _)| tool).eq(&tools)
            && self.menus == menus
        {
            return;
        }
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
                Command::Label => {
                    let label = gtk::Label::new(Some(&tool.label));
                    if !preview {
                        label.add_css_class("heading");
                        label.set_xalign(0.);
                        label.set_hexpand(true);
                    }
                    label.upcast()
                }
                Command::Show(m) => {
                    let button = gtk::MenuButton::new();
                    button.set_label(&tool.label);
                    button.add_css_class("flat");
                    if let Some((_, items)) = menus.iter().find(|(menu, _)| menu == m) {
                        button.set_popover(Some(&popover(items, viewer, preview, queue, None)));
                    }
                    button.upcast()
                }
                Command::Run(_) | Command::Copy(_) => {
                    let button = gtk::Button::new();
                    if let Some(svg) = tool.icon {
                        button.set_child(Some(&image(&self.textures, svg, theme)));
                        button.set_tooltip_text(Some(&tool.label));
                        button.update_property(&[gtk::accessible::Property::Label(&tool.label)]);
                    } else {
                        button.set_label(&tool.label);
                    }
                    button.add_css_class("flat");
                    if tool.checked {
                        button.add_css_class("selected");
                    }
                    if preview && matches!(tool.command, Command::Copy(_)) {
                        button.set_hexpand(true);
                        button.set_halign(gtk::Align::End);
                    }
                    button.set_sensitive(tool.enabled);
                    let send = queue.clone();
                    let command = tool.command.clone();
                    button.connect_clicked(move |_| match &command {
                        Command::Run(action) => send.action(action.clone()),
                        Command::Copy(path) => send.send(Event::Copy(preview, path.clone())),
                        _ => {}
                    });
                    button.upcast()
                }
            };
            self.root.append(&widget);
            self.tools.push((tool, widget));
        }
        if theme == Theme::Mac {
            if self.appearance != appearance {
                self.root.prepend(controls);
            }
        } else {
            controls.set_hexpand(
                preview
                    && !self
                        .tools
                        .iter()
                        .any(|(t, _)| matches!(t.command, Command::Copy(_))),
            );
            controls.set_halign(gtk::Align::End);
            if self.appearance != appearance {
                self.root.append(controls);
            } else {
                self.root
                    .reorder_child_after(controls, self.tools.last().map(|(_, w)| w));
            }
        }
        if let Some(i) = restore {
            self.tools[i].1.grab_focus();
        }
        self.menus = menus;
        self.appearance = appearance;
    }
}
