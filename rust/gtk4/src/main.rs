mod canvas;
mod geometry;
mod input;
mod toolbar;

use canvas::Canvas;
use gtk4::{self as gtk, gdk::ModifierType, gio, glib, prelude::*};
use imageviewer_core::viewer::{Action, Viewer};
use std::{cell::Cell, time::Duration};

enum Event {
    Action(Action),
    Key(String, ModifierType, bool),
    Reveal(bool),
    Copy(bool),
    Context(bool, i32, i32),
    Resize,
    Quit,
}

#[derive(Clone)]
struct Queue(async_channel::Sender<Event>);

impl Queue {
    fn send(&self, event: Event) {
        let _ = self.0.try_send(event);
    }
    fn action(&self, action: Action) {
        self.send(Event::Action(action));
    }
}

struct Screen {
    window: gtk::ApplicationWindow,
    preview: bool,
    canvas: Canvas,
    toolbar: toolbar::Bar,
    queue: Queue,
    status: gtk::Label,
    welcome: gtk::Label,
    size: (i32, i32),
    full: bool,
    reveal: bool,
}

impl Screen {
    fn new(app: &gtk::Application, queue: &Queue, preview: bool, viewer: &mut Viewer) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("ImageViewer")
            .build();
        geometry::restore(&window, *viewer.geometry(preview));
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let canvas = Canvas::create(queue.clone());
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&canvas));
        let welcome = gtk::Label::new(None);
        welcome.add_css_class("title-2");
        welcome.set_can_target(false);
        overlay.add_overlay(&welcome);
        let toolbar = toolbar::Bar::new();
        let status = gtk::Label::builder()
            .xalign(0.)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        status.add_css_class("dim-label");
        content.append(&toolbar.root);
        content.append(&overlay);
        content.append(&status);
        window.set_child(Some(&content));
        let send = queue.clone();
        window.connect_close_request(move |_| {
            send.send(if preview {
                Event::Action(Action::Close)
            } else {
                Event::Quit
            });
            glib::Propagation::Stop
        });
        let screen = Self {
            window,
            canvas,
            preview,
            toolbar,
            status,
            welcome,
            queue: queue.clone(),
            size: (0, 0),
            full: false,
            reveal: false,
        };
        input::connect(&screen, queue);
        screen
    }

    fn update(&mut self, v: &mut Viewer, dirty: bool) {
        if self.preview && !v.has_preview() {
            if self.window.is_visible() {
                geometry::record(&self.window, v.geometry(true));
                self.canvas.update(Vec::new());
                self.window.hide();
            }
            return;
        }
        let size = (self.canvas.width(), self.canvas.height());
        if !dirty && size == self.size && self.window.is_visible() {
            return;
        }
        self.size = size;
        let full = self.preview && v.fullscreen();
        if full != self.full {
            self.full = full;
            self.reveal = false;
            if full {
                self.window.fullscreen();
            } else {
                self.window.unfullscreen();
            }
        }
        self.toolbar.root.set_visible(!full || self.reveal);
        self.status.set_visible(!full);
        self.window.set_title(Some(&v.title(self.preview)));
        let status = v.status(self.preview);
        self.status.set_text(&status);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let cards = if self.preview {
            v.preview(w, h).into_iter().collect()
        } else {
            v.gallery(w, h)
        };
        self.welcome.set_visible(cards.is_empty());
        if cards.is_empty() {
            self.welcome.set_text(if self.preview {
                &status
            } else {
                "打开文件夹或将图片拖到这里"
            });
        }
        self.toolbar.update(v, self.preview, w, &self.queue);
        self.canvas.update(cards);
        if !self.window.is_visible() {
            self.window.present();
            self.canvas.grab_focus();
        }
    }
}

fn run(app: &gtk::Application, mut viewer: Viewer) {
    toolbar::install_style();
    let (send, events) = async_channel::unbounded();
    let queue = Queue(send);
    let mut gallery = Screen::new(app, &queue, false, &mut viewer);
    let mut preview = Screen::new(app, &queue, true, &mut viewer);

    let mut dark = None;
    let app = app.clone();
    glib::spawn_future_local(async move {
        let mut next = None;
        loop {
            let mut dirty = false;
            for event in next
                .take()
                .into_iter()
                .chain(std::iter::from_fn(|| events.try_recv().ok()))
            {
                match event {
                    Event::Resize => continue,
                    Event::Quit => {
                        geometry::record(&gallery.window, viewer.geometry(false));
                        geometry::record(&preview.window, viewer.geometry(true));
                        viewer.save();
                        app.quit();
                        return;
                    }
                    Event::Reveal(value) => {
                        if !preview.full || preview.reveal == value {
                            continue;
                        }
                        preview.reveal = value;
                    }
                    Event::Context(owner, x, y) => {
                        let screen = if owner { &preview } else { &gallery };
                        toolbar::context(&screen.canvas, x, y, &viewer, owner, &queue);
                        continue;
                    }
                    Event::Copy(owner) => {
                        if let Some(path) = viewer.current(owner) {
                            gallery.window.clipboard().set_text(&path.to_string_lossy());
                        }
                    }
                    Event::Action(action) => {
                        let focus =
                            matches!(action, Action::Preview(_) | Action::File | Action::Open(_));
                        viewer.dispatch(action);
                        if focus && viewer.has_preview() && preview.window.is_visible() {
                            preview.window.present();
                        }
                    }
                    Event::Key(key, mods, in_preview) => {
                        if !viewer.key(
                            &key,
                            mods.intersects(ModifierType::CONTROL_MASK | ModifierType::META_MASK),
                            mods.contains(ModifierType::SHIFT_MASK),
                            mods.contains(ModifierType::ALT_MASK),
                            in_preview,
                        ) {
                            continue;
                        }
                        if !in_preview
                            && matches!(key.as_str(), "Return" | "space")
                            && viewer.has_preview()
                            && preview.window.is_visible()
                        {
                            preview.window.present();
                        }
                    }
                }
                dirty = true;
            }
            let updates = viewer.tick();
            if dark != Some(viewer.dark()) {
                if let Some(settings) = gtk::Settings::default() {
                    settings.set_gtk_application_prefer_dark_theme(viewer.dark());
                }
                dark = Some(viewer.dark());
            }
            gallery.update(&mut viewer, dirty || updates.gallery);
            preview.update(&mut viewer, dirty || updates.preview);
            if viewer.busy() {
                glib::timeout_future(Duration::from_millis(20)).await;
            } else {
                next = events.recv().await.ok();
                if next.is_none() {
                    break;
                }
            }
        }
    });
}

fn main() -> std::io::Result<()> {
    let viewer = Cell::new(Some(Viewer::new()?));
    let app = gtk::Application::builder()
        .application_id("io.github.gyl30.ImageViewerGtk")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        if let Some(viewer) = viewer.take() {
            run(app, viewer)
        }
    });
    app.run_with_args::<&str>(&[]);
    Ok(())
}
