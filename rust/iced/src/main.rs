#[cfg(target_os = "linux")]
mod accessibility;
mod frame;
mod input;
mod pinch;
#[cfg(target_os = "linux")]
mod startup;
mod style;
mod surface;
mod toolbar;
#[cfg(target_os = "linux")]
mod x11;

use std::{cell::Cell, path::PathBuf, time::Duration};

use iced::{
    Element, Point, Size, Subscription, Task, event, futures::StreamExt, keyboard, time,
    widget::column, window,
};
use imageviewer_core::{
    icons,
    layout::BarHeights,
    platform::accepts_drop,
    viewer::{Action, Command, Menu, Navigation, Viewer, navigate_focused},
};
use surface::Surface;
use toolbar::Popup;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    return startup::run(run);
    #[cfg(not(target_os = "linux"))]
    run()
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let viewer = Cell::new(Some(Viewer::new()?));
    iced::daemon(
        move || App::new(viewer.take().expect("每个进程仅初始化一个查看器")),
        App::update,
        App::view,
    )
    .title(|app: &App, id| app.viewer.title(id != app.gallery.id))
    .theme(|app: &App, _| style::theme(app.viewer.theme()))
    .subscription(App::subscription)
    .run()?;
    Ok(())
}

#[derive(Debug, Clone)]
enum Message {
    #[cfg(target_os = "linux")]
    Accessibility(window::Id, accessibility::Event),
    #[cfg(target_os = "linux")]
    WindowBackend(window::Id, Option<x11::Frame>),
    Tick,
    SheetSize(imageviewer_core::viewer::shortcuts::Panel),
    Action(Action),
    Key(window::Id, String, keyboard::Modifiers),
    BoundaryReleased(window::Id, String),
    Resized(window::Id, Size),
    Rescaled(window::Id, f32),
    Moved(window::Id, Point),
    Bounds(window::Id, Size, Option<Point>, bool),
    Close(window::Id),
    Drag(window::Id),
    Minimize(window::Id),
    Resize(window::Id, window::Direction),
    DragEntered(window::Id),
    Dropped(window::Id, PathBuf),
    ToggleMaximize(window::Id),
    ShowControls(bool),
    Context {
        preview: bool,
        position: Point,
        index: Option<usize>,
    },
    ShowMenu(Popup),
    Dismiss,
    CopyPath(bool, Option<PathBuf>),
}

struct Window {
    #[cfg(target_os = "linux")]
    accessibility: accessibility::Accessibility,
    id: window::Id,
    size: Size,
    surface: Surface,
    bars: BarHeights,
    maximized: bool,
    #[cfg(target_os = "linux")]
    restore_position: Option<[f32; 2]>,
    #[cfg(target_os = "linux")]
    frame: Option<x11::Frame>,
    #[cfg(target_os = "linux")]
    pinch: Option<x11::Pinch>,
}

impl Window {
    fn open(viewer: &mut Viewer, preview: bool) -> (Self, Task<Message>) {
        let saved = *viewer.geometry(preview);
        let [w, h] = saved.size.unwrap_or(if preview {
            [1200., 800.]
        } else {
            [1024., 768.]
        });
        let size = Size::new(w, h);
        let (id, task) = window::open(window::Settings {
            size,
            min_size: Some(Size::new(420., 300.)),
            position: saved.position.map_or(window::Position::Centered, |[x, y]| {
                window::Position::Specific(Point::new(x, y))
            }),
            maximized: saved.maximized,
            exit_on_close_request: false,
            decorations: false,
            ..Default::default()
        });
        let fullscreen = preview && saved.fullscreen;
        let task = task.then(move |id| {
            let mode = if fullscreen {
                window::set_mode(id, window::Mode::Fullscreen)
            } else {
                Task::none()
            };
            let scale = window::scale_factor(id).then(move |scale| {
                let update = Task::done(Message::Rescaled(id, scale));
                #[cfg(target_os = "linux")]
                let update = update.chain(window::run(id, move |handle| {
                    let frame = imageviewer_core::platform::x11::window_id(handle)
                        .map(|id| x11::Frame { id, scale });
                    Message::WindowBackend(id, frame)
                }));
                update
            });
            Task::batch([mode, scale])
        });
        #[cfg(target_os = "linux")]
        let (accessibility, task) = {
            let (adapter, events) = accessibility::Accessibility::open(id);
            (adapter, Task::batch([task, events]))
        };
        (
            Self {
                #[cfg(target_os = "linux")]
                accessibility,
                id,
                size,
                surface: Surface::new(preview),
                bars: BarHeights::for_window(preview),
                maximized: saved.maximized,
                #[cfg(target_os = "linux")]
                restore_position: None,
                #[cfg(target_os = "linux")]
                frame: None,
                #[cfg(target_os = "linux")]
                pinch: None,
            },
            task,
        )
    }

    fn viewport(&self, controls: bool) -> Size {
        let chrome = if controls { self.bars.total() } else { 0. };
        Size::new(self.size.width.max(1.), (self.size.height - chrome).max(1.))
    }
}

struct App {
    sheet: imageviewer_core::viewer::shortcuts::Panel,
    viewer: Viewer,
    gallery: Window,
    drop_handled: bool,
    returning_to_gallery: bool,
    preview: Option<Window>,
    reveal: bool,
    context: Option<Popup>,
    cursor: Option<(bool, Command)>,
    icons: icons::Cache<iced::widget::image::Handle>,
}

impl App {
    fn new(mut viewer: Viewer) -> (Self, Task<Message>) {
        let (gallery, task) = Window::open(&mut viewer, false);
        let (wake, events) = iced::futures::channel::mpsc::unbounded();
        viewer.watch_updates(move || {
            let _ = wake.unbounded_send(());
        });
        // 工作线程发出静图及关闭帧通道时会连续唤醒两次。
        let task = Task::batch([task, Task::run(events.ready_chunks(2), |_| Message::Tick)]);
        (
            Self {
                viewer,
                gallery,
                sheet: Default::default(),
                drop_handled: false,
                returning_to_gallery: false,
                preview: None,
                reveal: false,
                context: None,
                cursor: None,
                icons: Default::default(),
            },
            task,
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = event::listen_with(input::translate);
        if !self.viewer.busy() {
            return events;
        }
        let timer = time::every(Duration::from_millis(24)).map(|_| Message::Tick);
        Subscription::batch([events, timer])
    }

    fn control_key(
        &mut self,
        preview: bool,
        key: &str,
        mods: keyboard::Modifiers,
    ) -> Option<Task<Message>> {
        if let Some(dialog) = self.viewer.dialog() {
            if dialog.preview != preview || dialog.picker().is_some() {
                return None;
            }
            let window = if preview {
                self.preview.as_ref()?
            } else {
                &self.gallery
            };
            return toolbar::scroll_dialog(key, window.size, dialog.rows().map(|_| self.sheet));
        }
        let ctrl = mods.control() || mods.command();
        if let Some(menu) = Menu::shortcut(key, ctrl, mods.shift(), mods.alt(), preview) {
            let position = if menu == Menu::Recent {
                Point::new(8., BarHeights::for_window(preview).menu_y())
            } else {
                let size = if preview {
                    self.preview.as_ref()?.size
                } else {
                    self.gallery.size
                };
                Point::new(size.width / 2., size.height / 2.)
            };
            self.cursor = None;
            self.context = Some(Popup {
                parent: None,
                preview,
                menu,
                position,
            });
            return Some(Task::none());
        }
        let popup = self.context.filter(|p| p.preview == preview);
        let focus = self
            .cursor
            .as_ref()
            .filter(|(owner, _)| *owner == preview)
            .map(|(_, command)| command);
        if matches!(key, "left" | "escape")
            && let Some(popup) = popup
            && let Some(parent) = popup.parent
        {
            self.context = Some(Popup {
                menu: parent,
                parent: None,
                ..popup
            });
            self.cursor = Some((preview, Command::Show(popup.menu)));
            return Some(Task::none());
        }
        if popup.is_some() || focus.is_some() || key == "tab" {
            let size = if preview {
                self.preview.as_ref().map_or(self.gallery.size, |w| w.size)
            } else {
                self.gallery.size
            };
            let items = if let Some(p) = popup {
                self.viewer.menu(p.menu, preview)
            } else {
                self.viewer.toolbar(
                    preview,
                    self.viewer
                        .theme()
                        .toolbar_width(size.width, !(preview && self.viewer.fullscreen())),
                )
            };
            match navigate_focused(&items, popup.map(|p| p.menu), focus, key, mods.shift()) {
                Navigation::Focus(index) => {
                    self.cursor = index.map(|i| (preview, items[i].command.clone()));
                    if let Some(i) = index
                        && popup.is_some()
                    {
                        use iced::widget::operation::{AbsoluteOffset, scroll_to};
                        return Some(scroll_to(
                            "viewer-menu",
                            AbsoluteOffset {
                                x: 0.,
                                y: (i as f32 * 32. - size.height / 2.).max(0.),
                            },
                        ));
                    }
                    return Some(Task::none());
                }
                Navigation::Activate(c) => {
                    if let Some(msg) = self.command_message(preview, c) {
                        let task = self.handle(msg);
                        if let Some(popup) = self.context {
                            self.cursor = self
                                .viewer
                                .menu(popup.menu, preview)
                                .into_iter()
                                .find(|item| item.enabled)
                                .map(|item| (preview, item.command));
                        }
                        return Some(task);
                    }
                }
                Navigation::Dismiss => return Some(self.handle(Message::Dismiss)),
                Navigation::Pass => {}
            }
        }
        if ctrl && !mods.alt() && !mods.shift() && key == "c" {
            return Some(self.handle(Message::CopyPath(preview, None)));
        }
        None
    }

    fn command_message(&self, preview: bool, command: Command) -> Option<Message> {
        self.context
            .filter(|p| p.preview == preview)
            .unwrap_or(Popup {
                parent: None,
                preview,
                menu: Menu::Background,
                position: Point::new(8., BarHeights::for_window(preview).menu_y()),
            })
            .message(command)
    }

    fn preview_controls(&self) -> bool {
        !self.viewer.fullscreen()
            || self.reveal
            || matches!(self.cursor, Some((true, _)))
            || self.context.is_some_and(|p| p.preview)
    }

    fn refresh_preview(&mut self) {
        let controls = self.preview_controls();
        if let Some(window) = &mut self.preview {
            let size = window.viewport(controls);
            window.surface.auto_hide_cursor = self.viewer.fullscreen();
            self.viewer.poll_preview();
            window
                .surface
                .replace(self.viewer.preview_or_thumbnail(size.width, size.height));
        }
    }

    // X11 合并连续的缩放和移动事件时，winit 可能只报告尺寸变化。
    fn save_position(&mut self, preview: bool) {
        #[cfg(target_os = "linux")]
        {
            let window = if preview {
                self.preview.as_ref()
            } else {
                Some(&self.gallery)
            };
            if let Some(frame) = window.and_then(|w| w.frame)
                && !self.viewer.geometry(preview).maximized
                && let Some(pos) = frame.outer_position()
            {
                self.viewer.geometry(preview).position = Some(pos);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = preview;
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if matches!(message, Message::ShowControls(show) if self.reveal == show) {
            return Task::none();
        }
        let task = self.handle(message);
        if self.viewer.dialog().is_none() {
            self.sheet = Default::default();
        }
        #[cfg(target_os = "linux")]
        self.update_accessibility();
        task
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        let was_fullscreen = self.viewer.fullscreen();
        let mut effect = Task::none();
        let mut refresh_gallery = true;
        let mut refresh_preview = true;
        if matches!(
            message,
            Message::Key(..) | Message::Action(_) | Message::Context { .. } | Message::ShowMenu(_)
        ) {
            self.returning_to_gallery = false;
        }
        if let Message::Key(id, key, mods) = &message {
            let controls = self.preview_controls();
            if let Some(task) = self.control_key(*id != self.gallery.id, key, *mods) {
                if controls != self.preview_controls() {
                    self.refresh_preview();
                }
                return task;
            }
        }
        let dialog_title = self.viewer.dialog().map(|d| d.title());
        let parent_menu = self.context;
        if matches!(
            message,
            Message::Action(_)
                | Message::Close(_)
                | Message::Context { .. }
                | Message::ShowMenu(_)
                | Message::Dismiss
                | Message::CopyPath(..)
        ) {
            self.context = None;
            self.cursor = None;
        }
        match message {
            #[cfg(target_os = "linux")]
            Message::Accessibility(id, event) => {
                return self
                    .accessibility_event(id, event)
                    .map_or_else(Task::none, |msg| self.handle(msg));
            }
            #[cfg(target_os = "linux")]
            Message::WindowBackend(id, x11) => {
                if id == self.gallery.id {
                    self.gallery.frame = x11;
                } else if let Some(window) = self.preview.as_mut().filter(|window| window.id == id)
                {
                    window.surface.wheel_buttons =
                        x11.is_some() && imageviewer_core::platform::x11::wheel_buttons_only();
                    window.frame = x11;
                    window.pinch = x11.and_then(|frame| x11::Pinch::listen(frame.id));
                }
                return Task::none();
            }
            Message::BoundaryReleased(id, key) => {
                if id == self.gallery.id && self.returning_to_gallery {
                    return self.handle(Message::Key(id, key, keyboard::Modifiers::empty()));
                }
                return Task::none();
            }
            Message::Drag(id) => return window::drag(id),
            Message::Minimize(id) => return window::minimize(id, true),
            Message::Resize(id, edge) => return window::drag_resize(id, edge),
            Message::DragEntered(id) => {
                if id == self.gallery.id {
                    self.drop_handled = false;
                }
                return Task::none();
            }
            Message::Dropped(id, path) => {
                if id != self.gallery.id || self.drop_handled || !accepts_drop(&path) {
                    return Task::none();
                }
                self.drop_handled = true;
                return self.handle(Message::Action(Action::Open(path)));
            }
            Message::ToggleMaximize(id) => return window::toggle_maximize(id),
            Message::Bounds(id, size, pos, maximized) => {
                let preview = id != self.gallery.id;
                if !preview
                    || (!was_fullscreen && self.preview.as_ref().is_some_and(|p| p.id == id))
                {
                    if preview {
                        if let Some(window) = &mut self.preview {
                            window.maximized = maximized;
                        }
                    } else {
                        self.gallery.maximized = maximized;
                    }
                    self.viewer.geometry(preview).record(
                        [size.width, size.height],
                        pos.map(|p| [p.x, p.y]),
                        maximized,
                    );
                }
                return Task::none();
            }
            Message::Moved(id, pos) => {
                if id != self.gallery.id && was_fullscreen {
                    return Task::none();
                }
                if let Some(window) = std::iter::once(&self.gallery)
                    .chain(&self.preview)
                    .find(|w| w.id == id)
                {
                    let size = window.size;
                    return window::is_maximized(id)
                        .map(move |m| Message::Bounds(id, size, Some(pos), m));
                }
                return Task::none();
            }
            Message::ShowMenu(mut popup) => {
                popup.parent = parent_menu
                    .filter(|p| p.preview == popup.preview)
                    .map(|p| p.menu);
                self.context = Some(popup);
            }
            Message::Dismiss => {}
            Message::CopyPath(preview, path) => {
                if let Some(path) = path.as_deref().or_else(|| self.viewer.current(preview)) {
                    effect = iced::clipboard::write(path.to_string_lossy().into_owned());
                    self.viewer.copied_path(preview);
                }
            }
            Message::Context {
                preview,
                position,
                index,
            } => {
                if !preview && let Some(i) = index {
                    self.viewer.dispatch(Action::SelectContext(i));
                }
                self.context = Some(Popup {
                    parent: None,
                    preview,
                    position,
                    menu: if preview || index.is_some() {
                        Menu::Context
                    } else {
                        Menu::Background
                    },
                });
            }
            Message::SheetSize(sheet) => {
                self.sheet = sheet;
                return Task::none();
            }
            Message::Tick => {
                #[cfg(target_os = "linux")]
                if let Some(window) = &mut self.preview
                    && let Some(factor) = window.pinch.as_mut().and_then(x11::Pinch::poll)
                    && let Some(point) = window.surface.pointer.get()
                    && self.context.is_none()
                    && self.viewer.dialog().is_none()
                {
                    self.viewer.dispatch(Action::ZoomAt(factor, point));
                    self.refresh_preview();
                }
                let updates = self
                    .viewer
                    .tick(self.context.is_some_and(|popup| popup.preview));
                if !updates.gallery && !updates.preview {
                    return Task::none();
                }
                refresh_gallery = updates.gallery;
                refresh_preview = updates.preview;
            }
            Message::Close(id) if id == self.gallery.id => {
                self.save_position(false);
                if !was_fullscreen {
                    self.save_position(true);
                }
                self.viewer.save();
                return iced::exit();
            }
            Message::Close(id) => {
                if self.preview.as_ref().is_some_and(|p| p.id == id) {
                    self.viewer.dispatch(Action::Close);
                }
            }
            Message::Key(id, key, modifiers) => {
                let preview = id != self.gallery.id;
                if preview && let Some(window) = &self.preview {
                    self.viewer
                        .set_preview_pointer(window.surface.pointer.get());
                }
                if !self.viewer.key(
                    &key,
                    modifiers.command() || modifiers.control(),
                    modifiers.shift(),
                    modifiers.alt(),
                    preview,
                ) {
                    return Task::none();
                }
                self.cursor = None;
                self.context = None;
            }
            Message::Action(action) => {
                if action == Action::ClearCache
                    && let Some(window) = &mut self.preview
                {
                    window.surface.clear_previews();
                }
                self.viewer.dispatch(action);
            }
            Message::Rescaled(id, scale) => {
                if let Some(window) = self.preview.as_mut().filter(|window| window.id == id)
                    && window.surface.scale != scale
                {
                    window.surface.scale = scale;
                    self.refresh_preview();
                }
                return Task::none();
            }
            Message::Resized(id, size) => {
                if id == self.gallery.id {
                    self.gallery.size = size;
                } else if let Some(window) = self.preview.as_mut().filter(|window| window.id == id)
                {
                    window.size = size;
                    #[cfg(target_os = "linux")]
                    if let Some(pos) = window.restore_position.take() {
                        effect = window::scale_factor(id).then(move |scale| {
                            window::run(id, move |handle| {
                                imageviewer_core::platform::x11::restore_outer_position(
                                    handle, scale, pos,
                                );
                            })
                            .discard()
                        });
                    }
                }
                if id == self.gallery.id || !was_fullscreen {
                    effect = effect.chain(
                        window::is_maximized(id).map(move |m| Message::Bounds(id, size, None, m)),
                    );
                }
            }
            Message::ShowControls(show) => self.reveal = show,
        }

        let fullscreen = self.viewer.fullscreen();
        if fullscreen != was_fullscreen {
            self.reveal = false;
        }
        if !was_fullscreen && self.preview.is_some() && (fullscreen || !self.viewer.has_preview()) {
            self.save_position(true);
        }
        let task = match (&mut self.preview, self.viewer.has_preview()) {
            (None, true) => {
                let (window, open) = Window::open(&mut self.viewer, true);
                self.preview = Some(window);
                open
            }
            (Some(window), false) => {
                let id = window.id;
                #[cfg(target_os = "linux")]
                {
                    self.returning_to_gallery = window.frame.is_some();
                }
                self.preview = None;
                Task::batch([window::close(id), window::gain_focus(self.gallery.id)])
            }
            (Some(window), true) if fullscreen != was_fullscreen => {
                #[cfg(target_os = "linux")]
                {
                    window.restore_position =
                        self.viewer.geometry(true).position.filter(|_| !fullscreen);
                }
                window::set_mode(
                    window.id,
                    if fullscreen {
                        window::Mode::Fullscreen
                    } else {
                        window::Mode::Windowed
                    },
                )
            }
            (Some(window), true) if self.viewer.take_preview_focus() => {
                window::minimize(window.id, false).chain(window::gain_focus(window.id))
            }
            _ => Task::none(),
        };
        if refresh_gallery {
            let size = self.gallery.viewport(true);
            self.gallery
                .surface
                .replace(self.viewer.gallery(size.width, size.height));
            self.gallery.surface.scroll = self.viewer.gallery_scroll();
        }
        if refresh_preview {
            self.refresh_preview();
        }
        let reset = if let (Some(title), Some(dialog)) = (dialog_title, self.viewer.dialog())
            && title != dialog.title()
        {
            toolbar::reset_dialog()
        } else {
            Task::none()
        };
        Task::batch([task, effect, reset])
    }

    fn view(&self, id: window::Id) -> Element<'_, Message> {
        let preview = id != self.gallery.id;
        #[cfg(target_os = "linux")]
        if preview || !self.viewer.has_preview() {
            startup::ready();
        }
        let window = if preview {
            let Some(window) = &self.preview else {
                return iced::widget::space().into();
            };
            window
        } else {
            &self.gallery
        };
        let focus = self
            .cursor
            .as_ref()
            .filter(|(owner, _)| *owner == preview)
            .map(|(_, command)| command);
        let picture = window
            .surface
            .view(|| toolbar::welcome(&self.viewer, &self.icons, preview));
        let fullscreen = preview && self.viewer.fullscreen();
        let mut content = column![];
        if !preview || self.preview_controls() {
            let (toolbar, status) = toolbar::bars(
                &self.viewer,
                id,
                preview,
                window.size.width,
                window.maximized,
                &self.icons,
                focus.filter(|_| self.context.is_none()),
            );
            content = content.push(toolbar).push(picture).push(status);
        } else {
            content = content.push(picture);
        }
        let content = if !fullscreen && !window.maximized {
            frame::frame(content.into(), id, window.size, self.viewer.theme())
        } else {
            content.into()
        };
        if let Some(d) = self.viewer.dialog() {
            return toolbar::modal(
                content,
                d,
                self.sheet,
                preview,
                window.size,
                self.viewer.theme(),
                &self.icons,
            );
        }
        if let Some(popup) = self.context
            && popup.preview == preview
        {
            return popup.view(content, &self.viewer, window.size, focus);
        }
        if fullscreen {
            let reveal = self.reveal;
            iced::widget::mouse_area(content)
                .on_move(move |point| {
                    Message::ShowControls(
                        imageviewer_core::layout::reveal_bars(point.y).unwrap_or(reveal),
                    )
                })
                .into()
        } else {
            content
        }
    }
}
