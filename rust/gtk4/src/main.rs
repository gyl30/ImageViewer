mod canvas;
mod dialog;
mod geometry;
mod input;
mod style;
mod toolbar;
mod welcome;

use canvas::Canvas;
use gtk4::{self as gtk, gdk::ModifierType, gio, glib, prelude::*};
use imageviewer_core::{
    layout::BarHeights,
    viewer::{Action, Menu, Viewer},
};
use std::{cell::Cell, time::Duration};

enum Event {
    Action(Action),
    Key(String, ModifierType, bool),
    Motion(f32),
    Copy(bool),
    Context(bool, Menu, i32, i32),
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
    progress: gtk::ProgressBar,
    welcome: welcome::Welcome,
    footer: gtk::Box,
    detail: gtk::Label,
    size: (i32, i32),
    full: bool,
    reveal: bool,
    cursor_timer: Option<glib::JoinHandle<()>>,
}

impl Screen {
    fn new(app: &gtk::Application, queue: &Queue, preview: bool) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("ImageViewer")
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let canvas = Canvas::create(queue.clone());
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&canvas));
        let welcome = welcome::Welcome::new(queue);
        overlay.add_overlay(&welcome.root);
        let heights = BarHeights::for_window(preview);
        let toolbar = toolbar::Bar::new();
        if !preview {
            toolbar.root.add_css_class("gallery-toolbar");
            toolbar.root.set_height_request(heights.toolbar as i32);
        }
        let status = gtk::Label::builder()
            .xalign(0.)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        footer.add_css_class("status");
        status.set_hexpand(true);
        let detail = gtk::Label::builder().margin_end(12).xalign(1.).build();
        if !preview {
            detail.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            detail.set_hexpand(true);
        }
        footer.set_height_request(heights.status as i32);
        footer.append(&status);
        let progress = gtk::ProgressBar::builder()
            .width_request(130)
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        if !preview {
            footer.append(&progress);
        }
        footer.append(&detail);
        let handle = gtk::WindowHandle::new();
        handle.set_child(Some(&toolbar.root));
        content.append(&handle);
        content.append(&overlay);
        content.append(&footer);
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
            progress,
            welcome,
            footer,
            detail,
            queue: queue.clone(),
            size: (0, 0),
            full: false,
            reveal: false,
            cursor_timer: None,
        };
        input::connect(&screen, queue);
        screen
    }

    fn reset_cursor(&mut self, auto_hide: bool) {
        if let Some(timer) = self.cursor_timer.take() {
            timer.abort();
        }
        self.window.set_cursor(None);
        if auto_hide {
            let window = self.window.downgrade();
            self.cursor_timer = Some(glib::spawn_future_local(async move {
                glib::timeout_future(imageviewer_core::layout::CURSOR_HIDE_DELAY).await;
                if let Some(window) = window.upgrade() {
                    window.set_cursor_from_name(Some("none"));
                }
            }));
        }
    }

    fn update(&mut self, v: &mut Viewer, dirty: bool) {
        if self.preview && !v.has_preview() {
            if self.window.is_visible() {
                if !self.full {
                    geometry::record(&self.window, v.geometry(true));
                }
                self.canvas.update(Vec::new(), v.dark(), None);
                self.window.hide();
                if self.full {
                    // 复用全屏表面会让 GTK 把屏幕尺寸当成普通窗口尺寸。
                    self.reset_cursor(false);
                    self.window.unfullscreen();
                    WidgetExt::unrealize(&self.window);
                }
            }
            return;
        }
        let size = (self.canvas.width(), self.canvas.height());
        let opening = !self.window.is_visible();
        if !dirty && size == self.size && !opening {
            return;
        }
        self.size = size;
        let full = self.preview && v.fullscreen();
        let apply_mode = self.preview && (opening || full != self.full);
        if apply_mode {
            if full {
                geometry::record(&self.window, v.geometry(true));
            }
            self.reset_cursor(full);
            self.full = full;
            self.reveal = false;
        }
        let bars = !full || self.reveal;
        self.toolbar.root.set_visible(bars);
        self.footer.set_visible(bars);
        self.window.set_title(Some(&v.title(self.preview)));
        let status = v.status(self.preview);
        self.status.set_text(&status);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let cards = if self.preview {
            v.preview(w, h).into_iter().collect()
        } else {
            v.gallery(w, h)
        };
        let detail = v.status_detail(self.preview);
        self.detail.set_text(&detail);
        self.detail
            .set_tooltip_text((!detail.is_empty()).then_some(&detail));
        self.status
            .set_tooltip_text(Some(&v.status_tip(self.preview)));
        if !self.preview {
            let progress = v.scan_progress();
            self.progress.set_visible(progress.is_some());
            if let Some(fraction) = progress {
                if fraction == 0. {
                    self.progress.pulse();
                } else {
                    self.progress.set_fraction(fraction.into());
                }
            }
        }
        self.welcome.update(v, self.preview, cards.is_empty());
        self.toolbar.update(v, self.preview, w, &self.queue);
        let scroll = v.gallery_scroll().filter(|_| !self.preview);
        self.canvas.update(cards, v.dark(), scroll);
        if opening {
            geometry::present(&self.window, *v.geometry(self.preview), self.preview);
            self.canvas.grab_focus();
        }
        if apply_mode {
            self.window.set_fullscreened(full);
        }
    }
}

fn run(app: &gtk::Application, mut viewer: Viewer) {
    let style = style::install();
    let (send, events) = async_channel::unbounded();
    let queue = Queue(send);
    let mut gallery = Screen::new(app, &queue, false);
    let mut preview = Screen::new(app, &queue, true);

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
                    Event::Motion(y) => {
                        if !preview.full || !preview.window.is_visible() {
                            continue;
                        }
                        let value =
                            imageviewer_core::layout::reveal_bars(y).unwrap_or(preview.reveal);
                        preview.reset_cursor(!value || y >= BarHeights::PREVIEW.toolbar);
                        if preview.reveal == value {
                            continue;
                        }
                        preview.reveal = value;
                    }
                    Event::Context(owner, menu, x, y) => {
                        let screen = if owner { &preview } else { &gallery };
                        toolbar::context(&screen.canvas, x, y, &viewer, owner, menu, &queue);
                        continue;
                    }
                    Event::Copy(owner) => {
                        if let Some(path) = viewer.current(owner) {
                            gallery.window.clipboard().set_text(&path.to_string_lossy());
                            if !owner {
                                viewer.copied_path();
                            }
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
                        if in_preview {
                            viewer.set_preview_pointer(input::pointer_position(
                                &preview.canvas,
                                None,
                            ));
                        }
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
                while let Some(prompt) = viewer.dialog() {
                    let parent = if prompt.preview {
                        &preview.window
                    } else {
                        &gallery.window
                    };
                    let alternate = dialog::show(parent, prompt).await;
                    viewer.dispatch(Action::Respond(alternate));
                }
                dirty = true;
            }
            let updates = viewer.tick();
            if dark != Some(viewer.dark()) {
                style::apply(&style, viewer.dark());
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
