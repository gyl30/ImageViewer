mod input;
mod surface;
mod toolbar;

use std::{cell::Cell, time::Duration};

use iced::{
    Alignment, Element, Fill, Point, Size, Subscription, Task, Theme, event, keyboard, time,
    widget::{canvas, column, container, text},
    window,
};
use imageviewer_core::{
    icons,
    viewer::{Action, Command, Menu, Navigation, Viewer, navigate_focused},
};
use surface::Surface;
use toolbar::Popup;

const STATUS_HEIGHT: f32 = 30.;
const TOOLBAR_HEIGHT: f32 = 48.;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let viewer = Cell::new(Some(Viewer::new()?));
    iced::daemon(
        move || App::new(viewer.take().expect("每个进程仅初始化一个查看器")),
        App::update,
        App::view,
    )
    .title(|app: &App, id| app.viewer.title(id != app.gallery.id))
    .theme(|app: &App, _| {
        if app.viewer.dark() {
            Theme::Dark
        } else {
            Theme::Light
        }
    })
    .subscription(App::subscription)
    .run()?;
    Ok(())
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Action(Action),
    Key(window::Id, String, keyboard::Modifiers),
    Resized(window::Id, Size),
    Moved(window::Id, Point),
    Bounds(window::Id, Size, Option<Point>, bool),
    Close(window::Id),
    ShowControls(bool),
    Context {
        preview: bool,
        position: Point,
        index: Option<usize>,
    },
    ShowMenu(Popup),
    Dismiss,
    CopyPath(bool),
}

struct Window {
    id: window::Id,
    size: Size,
    surface: Surface,
}

impl Window {
    fn open(viewer: &mut Viewer, preview: bool) -> (Self, Task<Message>) {
        let saved = viewer.geometry(preview);
        let [w, h] = saved.size.unwrap_or([1200., 800.]);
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
        (
            Self {
                id,
                size,
                surface: Surface::new(preview),
            },
            task.discard(),
        )
    }

    fn viewport(&self, controls: bool) -> Size {
        let chrome = if controls {
            STATUS_HEIGHT + TOOLBAR_HEIGHT
        } else {
            0.
        };
        Size::new(self.size.width.max(1.), (self.size.height - chrome).max(1.))
    }
}

struct App {
    viewer: Viewer,
    gallery: Window,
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
        let ctrl = mods.control() || mods.command();
        if let Some(menu) = Menu::shortcut(key, ctrl, mods.alt(), preview) {
            self.cursor = None;
            self.context = Some(Popup {
                preview,
                menu,
                position: Point::new(112., 44.),
            });
            return Some(Task::none());
        }
        if ctrl && key == "c" {
            return Some(self.update(Message::CopyPath(preview)));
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
                    let source = popup.unwrap_or(Popup {
                        preview,
                        menu: Menu::More,
                        position: Point::new(112., 44.),
                    });
                    if let Some(msg) = source.message(c) {
                        return Some(self.update(msg));
                    }
                }
                Navigation::Dismiss => return Some(self.update(Message::Dismiss)),
                Navigation::Pass => {}
            }
        }
        None
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let was_fullscreen = self.viewer.fullscreen();
        let mut bounds = Task::none();
        let mut focus_preview = false;
        let mut refresh_gallery = true;
        let mut refresh_preview = true;
        if let Message::Key(id, key, mods) = &message
            && let Some(task) = self.control_key(*id != self.gallery.id, key, *mods)
        {
            return task;
        }
        if !matches!(
            message,
            Message::Tick
                | Message::ShowControls(_)
                | Message::Resized(_, _)
                | Message::Bounds(..)
                | Message::Moved(..)
        ) {
            self.context = None;
            self.cursor = None;
        }
        match message {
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
            Message::ShowMenu(popup) => {
                self.context = Some(popup);
                return Task::none();
            }
            Message::Dismiss => return Task::none(),
            Message::CopyPath(preview) => {
                return self
                    .viewer
                    .current(preview)
                    .map_or_else(Task::none, |path| {
                        iced::clipboard::write(path.to_string_lossy().into_owned())
                    });
            }
            Message::Context {
                preview,
                position,
                index,
            } => {
                if !preview && let Some(i) = index {
                    self.viewer.dispatch(Action::Select(i));
                }
                self.cursor = None;
                self.context = Some(Popup {
                    preview,
                    position,
                    menu: Menu::Context,
                });
            }
            Message::Tick => {
                let updates = self.viewer.tick();
                if !updates.gallery && !updates.preview {
                    return Task::none();
                }
                refresh_gallery = updates.gallery;
                refresh_preview = updates.preview;
            }
            Message::Close(id) if id == self.gallery.id => {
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
                if !self.viewer.key(
                    &key,
                    modifiers.command() || modifiers.control(),
                    modifiers.shift(),
                    modifiers.alt(),
                    preview,
                ) {
                    return Task::none();
                }
                focus_preview = !preview && matches!(key.as_str(), "enter" | "space");
            }
            Message::Action(action) => {
                focus_preview = matches!(action, Action::Preview(_));
                self.viewer.dispatch(action);
            }
            Message::Resized(id, size) => {
                if id == self.gallery.id {
                    self.gallery.size = size;
                } else if let Some(window) = self.preview.as_mut().filter(|window| window.id == id)
                {
                    window.size = size;
                }
                if id == self.gallery.id || !was_fullscreen {
                    bounds =
                        window::is_maximized(id).map(move |m| Message::Bounds(id, size, None, m));
                }
            }
            Message::ShowControls(show) if show == self.reveal => return Task::none(),
            Message::ShowControls(show) => self.reveal = show,
        }

        let fullscreen = self.viewer.fullscreen();
        if fullscreen != was_fullscreen {
            self.reveal = false;
        }
        let task = match (&self.preview, self.viewer.has_preview()) {
            (None, true) => {
                let (window, open) = Window::open(&mut self.viewer, true);
                self.preview = Some(window);
                open
            }
            (Some(window), false) => {
                let id = window.id;
                self.preview = None;
                Task::batch([window::close(id), window::gain_focus(self.gallery.id)])
            }
            (Some(window), true) if fullscreen != was_fullscreen => window::set_mode(
                window.id,
                if fullscreen {
                    window::Mode::Fullscreen
                } else {
                    window::Mode::Windowed
                },
            ),
            (Some(window), true) if focus_preview => window::gain_focus(window.id),
            _ => Task::none(),
        };
        if refresh_gallery {
            let size = self.gallery.viewport(true);
            self.gallery
                .surface
                .replace(self.viewer.gallery(size.width, size.height));
        }
        if refresh_preview && let Some(window) = &mut self.preview {
            let size = window.viewport(!fullscreen || self.reveal);
            window
                .surface
                .replace(self.viewer.preview(size.width, size.height));
        }
        Task::batch([task, bounds])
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
        let picture: Element<'_, Message> = if window.surface.empty() {
            let prompt = if preview {
                self.viewer.status(true)
            } else {
                "将文件夹或图片拖到这里，或按 Ctrl+O 打开文件夹".to_owned()
            };
            iced::widget::center(text(prompt).size(17)).into()
        } else {
            canvas(&window.surface).width(Fill).height(Fill).into()
        };
        let fullscreen = preview && self.viewer.fullscreen();
        let mut content = column![];
        if !fullscreen
            || self.reveal
            || focus.is_some()
            || self.context.is_some_and(|p| p.preview == preview)
        {
            let toolbar = toolbar::view(
                &self.viewer,
                preview,
                window.size.width,
                &self.icons,
                focus.filter(|_| self.context.is_none()),
            );
            let status = text(self.viewer.status(preview))
                .wrapping(text::Wrapping::None)
                .size(13);
            content = content
                .push(
                    container(toolbar)
                        .height(TOOLBAR_HEIGHT)
                        .padding([0, 12])
                        .align_y(Alignment::Center),
                )
                .push(picture)
                .push(
                    container(status)
                        .width(Fill)
                        .clip(true)
                        .padding([0, 12])
                        .height(STATUS_HEIGHT)
                        .align_y(Alignment::Center),
                );
        } else {
            content = content.push(picture);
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
                    Message::ShowControls(if reveal {
                        point.y < TOOLBAR_HEIGHT + 12.
                    } else {
                        point.y <= 8.
                    })
                })
                .into()
        } else {
            content.into()
        }
    }
}
