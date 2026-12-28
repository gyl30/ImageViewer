#[cfg(target_os = "linux")]
mod accessibility;
mod input;
mod pinch;
mod style;
mod surface;
mod toolbar;
#[cfg(target_os = "linux")]
mod x11;

use std::{cell::Cell, path::PathBuf, time::Duration};

use iced::{
    Alignment, Element, Point, Size, Subscription, Task, event, keyboard, time,
    widget::{column, container},
    window,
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
    let viewer = Cell::new(Some(Viewer::new()?));
    iced::daemon(
        move || App::new(viewer.take().expect("每个进程仅初始化一个查看器")),
        App::update,
        App::view,
    )
    .title(|app: &App, id| app.viewer.title(id != app.gallery.id))
    .theme(|app: &App, _| style::theme(app.viewer.dark()))
    .subscription(App::subscription)
    .run()?;
    Ok(())
}

#[derive(Debug, Clone)]
enum Message {
    #[cfg(target_os = "linux")]
    Accessibility(window::Id, accessibility::Event),
    #[cfg(target_os = "linux")]
    PreviewBackend(window::Id, Option<x11::Frame>),
    Tick,
    Action(Action),
    Key(window::Id, String, keyboard::Modifiers),
    BoundaryReleased(window::Id, String),
    Resized(window::Id, Size),
    Moved(window::Id, Point),
    Bounds(window::Id, Size, Option<Point>, bool),
    Close(window::Id),
    Drag(window::Id),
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
    #[cfg(target_os = "linux")]
    restore_position: Option<[f32; 2]>,
    #[cfg(target_os = "linux")]
    frame: Option<x11::Frame>,
    #[cfg(target_os = "linux")]
    pinch: Option<x11::Pinch>,
}

impl Window {
    fn open(viewer: &mut Viewer, preview: bool) -> (Self, Task<Message>) {
        let saved = viewer.geometry(preview);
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
            ..Default::default()
        });
        let fullscreen = preview && saved.fullscreen;
        let task = task.then(move |id| {
            let mode = if fullscreen {
                window::set_mode(id, window::Mode::Fullscreen)
            } else {
                Task::none()
            };
            #[cfg(target_os = "linux")]
            if preview {
                let backend = window::scale_factor(id).then(move |scale| {
                    window::run(id, move |handle| {
                        let frame = imageviewer_core::platform::x11::window_id(handle)
                            .map(|id| x11::Frame { id, scale });
                        Message::PreviewBackend(id, frame)
                    })
                });
                return Task::batch([mode, backend]);
            }
            mode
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
        (
            Self {
                viewer,
                gallery,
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
            if dialog.preview != preview {
                return None;
            }
            let window = if preview {
                self.preview.as_ref()?
            } else {
                &self.gallery
            };
            return toolbar::scroll_dialog(key, window.size);
        }
        let ctrl = mods.control() || mods.command();
        if let Some(menu) = Menu::shortcut(key, ctrl, mods.shift(), mods.alt(), preview) {
            self.cursor = None;
            self.context = Some(Popup {
                preview,
                menu,
                position: Point::new(112., BarHeights::for_window(preview).menu_y()),
            });
            return Some(Task::none());
        }
        let popup = self.context.filter(|p| p.preview == preview);
        let focus = self
            .cursor
            .as_ref()
            .filter(|(owner, _)| *owner == preview)
            .map(|(_, command)| command);
        if popup.is_some() || focus.is_some() || key == "tab" {
            let size = if preview {
                self.preview.as_ref().map_or(self.gallery.size, |w| w.size)
            } else {
                self.gallery.size
            };
            let items = if let Some(p) = popup {
                self.viewer.menu(p.menu, preview, size.width)
            } else {
                self.viewer.toolbar(preview, size.width)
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
                        return Some(self.handle(msg));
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
                preview,
                menu: Menu::More,
                position: Point::new(112., BarHeights::for_window(preview).menu_y()),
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
            window
                .surface
                .replace(self.viewer.preview(size.width, size.height));
        }
    }

    fn save_preview_position(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(frame) = self.preview.as_ref().and_then(|window| window.frame)
            && !self.viewer.geometry(true).maximized
            && let Some(pos) = frame.outer_position()
        {
            self.viewer.geometry(true).position = Some(pos);
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if matches!(message, Message::ShowControls(show) if self.reveal == show) {
            return Task::none();
        }
        let task = self.handle(message);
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
            Message::PreviewBackend(id, x11) => {
                if let Some(window) = self.preview.as_mut().filter(|window| window.id == id) {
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
                popup.menu = self.viewer.open_menu(popup.menu, popup.preview);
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
                    preview,
                    position,
                    menu: if preview || index.is_some() {
                        Menu::Context
                    } else {
                        Menu::Background
                    },
                });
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
                if !was_fullscreen {
                    self.save_preview_position();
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
            Message::Action(action) => self.viewer.dispatch(action),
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
            self.save_preview_position();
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
                &self.icons,
                focus.filter(|_| self.context.is_none()),
            );
            content = content
                .push(
                    container(toolbar)
                        .height(window.bars.toolbar)
                        .padding([0, 12])
                        .align_y(Alignment::Center),
                )
                .push(picture)
                .push(status);
        } else {
            content = content.push(picture);
        }
        if let Some(d) = self.viewer.dialog() {
            return toolbar::modal(content.into(), d, preview, window.size);
        }
        if let Some(popup) = self.context
            && popup.preview == preview
        {
            return popup.view(content.into(), &self.viewer, window.size, focus);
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
            content.into()
        }
    }
}
