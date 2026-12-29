mod controls;
mod frame;
#[cfg(target_os = "linux")]
mod gl_fallback;
mod surface;
mod textures;

use std::{rc::Rc, time::Duration};

use gpui::{
    App, AsyncApp, Bounds, Entity, ExternalPaths, FocusHandle, KeyDownEvent, MouseButton, Pixels,
    Point, Role, ScrollHandle, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*,
    px, rgb, size,
};
use imageviewer_core::{
    icons,
    layout::{BarHeights, CURSOR_HIDE_DELAY, reveal_bars},
    platform::accepts_drop,
    viewer::{Action, Command, Menu, Navigation, Viewer, navigate_focused, shortcuts},
};

use controls::{Palette, Popup};
#[cfg(target_os = "linux")]
use imageviewer_core::platform::x11;
use surface::Drag;
use textures::Textures;

struct Session {
    platform: Rc<dyn gpui::Platform>,
    viewer: Viewer,
    wake: async_channel::Sender<()>,
    preview: Option<WindowHandle<PhotoWindow>>,
}

struct PhotoWindow {
    session: Entity<Session>,
    preview: bool,
    focus: FocusHandle,
    textures: Textures,
    menu: Option<Popup>,
    cursor: Option<Command>,
    menu_scroll: gpui::ScrollHandle,
    icons: icons::Cache<std::sync::Arc<gpui::RenderImage>>,
    drag: Option<Drag>,
    sheet: shortcuts::Panel,
    sheet_drag: Option<(Point<Pixels>, shortcuts::Edge, shortcuts::Bounds)>,
    hide_cursor: Option<gpui::Task<()>>,
    #[cfg(target_os = "linux")]
    hidden_cursor: Option<Box<x11::HiddenCursor>>,
    fullscreen: bool,
    custom_frame: bool,
    title: String,
    reveal: bool,
}

async fn open(
    session: Entity<Session>,
    preview: bool,
    cx: &mut AsyncApp,
) -> Option<WindowHandle<PhotoWindow>> {
    let saved = session.update(cx, |app, _| *app.viewer.geometry(preview));
    let [w, h] = saved.size.unwrap_or(if preview {
        [1200., 800.]
    } else {
        [1024., 768.]
    });
    let mut bounds = cx.update(|cx| Bounds::centered(None, size(px(w), px(h)), cx));
    if let Some([x, y]) = saved.position {
        bounds.origin = gpui::point(px(x), px(y));
    }
    let options = WindowOptions {
        window_bounds: Some(if saved.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
        window_decorations: Some(gpui::WindowDecorations::Client),
        window_min_size: Some(size(px(420.), px(280.))),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        #[cfg(target_os = "linux")]
        if !preview {
            gl_fallback::retry_if_needed(window);
        }
        cx.new(|cx| {
            let fullscreen = preview && saved.fullscreen;
            let custom_frame = matches!(
                window.window_decorations(),
                gpui::Decorations::Client { .. }
            );
            #[cfg(target_os = "linux")]
            let (custom_frame, position) = {
                let frameless =
                    !custom_frame && x11::window_id(window).is_some_and(x11::set_frameless);
                // 移除系统边框后，窗口管理器可能仍按旧边框偏移客户区。
                let origin = [bounds.origin.x.into(), bounds.origin.y.into()];
                (
                    custom_frame || frameless,
                    saved.position.or(frameless.then_some(origin)),
                )
            };
            window.on_next_frame(move |window, _| {
                #[cfg(target_os = "linux")]
                if let Some(pos) = position
                    && !saved.maximized
                    && let Some(id) = x11::window_id(window)
                {
                    x11::move_to(id, window.scale_factor(), pos);
                }
                if fullscreen && !window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            });
            cx.observe_window_bounds(window, |this: &mut PhotoWindow, window, cx| {
                if !this.fullscreen && !window.is_fullscreen() {
                    let bounds = window.bounds();
                    let pos = bounds.origin;
                    let size = bounds.size;
                    this.session.update(cx, |app, _| {
                        app.viewer.geometry(this.preview).record(
                            [size.width.into(), size.height.into()],
                            Some([pos.x.into(), pos.y.into()]),
                            window.is_maximized(),
                        );
                    });
                }
            })
            .detach();
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            cx.observe(&session, |_, session, cx| {
                let _ = session.read(cx).wake.try_send(());
                cx.notify();
            })
            .detach();
            PhotoWindow {
                session,
                preview,
                focus,
                textures: Textures::default(),
                menu: None,
                cursor: None,
                menu_scroll: gpui::ScrollHandle::new(),
                icons: Default::default(),
                drag: None,
                sheet: Default::default(),
                sheet_drag: None,
                hide_cursor: None,
                #[cfg(target_os = "linux")]
                hidden_cursor: None,
                fullscreen,
                custom_frame,
                title: String::new(),
                reveal: false,
            }
        })
    })
    .await
    .inspect_err(|error| eprintln!("无法打开窗口，{error}"))
    .ok()
}

fn launch(mut viewer: Viewer, platform: Rc<dyn gpui::Platform>, cx: &mut App) {
    let (wake, pending) = async_channel::bounded(1);
    let notify = wake.clone();
    viewer.watch_updates(move || {
        let _ = notify.try_send(());
    });
    let session = cx.new(|_| Session {
        platform,
        wake,
        viewer,
        preview: None,
    });
    cx.spawn(async move |cx| {
        let Some(main) = open(session.clone(), false, cx).await else {
            cx.update(|cx| cx.quit());
            return;
        };
        cx.update(|cx| {
            cx.activate(true);
            let session = session.clone();
            cx.on_window_closed(move |cx, id| {
                if id == main.window_id() {
                    session.read(cx).viewer.save();
                    cx.quit();
                } else {
                    session.update(cx, |app, cx| {
                        if app.preview.is_some_and(|handle| handle.window_id() == id) {
                            app.preview = None;
                            app.viewer.dispatch(Action::Close);
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        });

        loop {
            let (needs_preview, closing) = session.update(cx, |app, cx| {
                let menu_open = app
                    .preview
                    .and_then(|w| w.read(cx).ok())
                    .is_some_and(|w| w.menu.is_some());
                let updates = app.viewer.tick(menu_open);
                if updates.gallery {
                    cx.notify();
                } else if updates.preview
                    && let Some(handle) = app.preview
                {
                    let _ = handle.update(cx, |_, _, cx| cx.notify());
                }
                if app.viewer.take_preview_focus()
                    && let Some(handle) = app.preview
                {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
                if app.viewer.has_preview() {
                    (app.preview.is_none(), None)
                } else {
                    (false, app.preview.take())
                }
            });
            if let Some(handle) = closing {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            if needs_preview {
                let preview = open(session.clone(), true, cx).await;
                session.update(cx, |app, cx| {
                    app.preview = preview;
                    if preview.is_none() {
                        app.viewer.dispatch(Action::Close);
                        cx.notify();
                    }
                });
            }
            if session.read_with(cx, |app, _| app.viewer.busy()) {
                let poll = cx.background_executor().timer(Duration::from_millis(24));
                futures_lite::future::or(poll, async {
                    let _ = pending.recv().await;
                })
                .await;
            } else if pending.recv().await.is_err() {
                break;
            }
        }
    })
    .detach();
}

impl PhotoWindow {
    fn reset_cursor_timer(&mut self, window: &Window, cx: &Context<Self>) {
        #[cfg(target_os = "linux")]
        {
            self.hidden_cursor = None;
        }
        self.hide_cursor = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(CURSOR_HIDE_DELAY).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let session = this.session.read(cx);
                if window.is_window_hovered()
                    && window.is_window_active()
                    && window.is_fullscreen()
                    && session.viewer.fullscreen()
                    && session.viewer.dialog().is_none()
                    && this.menu.is_none()
                    && this.cursor.is_none()
                    && !this.reveal
                    && this.drag.is_none()
                {
                    // GPUI 的 X11 隐藏状态只能由鼠标事件解除，无法响应键盘退出全屏。
                    #[cfg(target_os = "linux")]
                    if let Some(id) = x11::window_id(window) {
                        this.hidden_cursor = x11::hide_cursor(id);
                        return;
                    }
                    session.platform.hide_cursor_until_mouse_moves();
                }
            });
        }));
    }

    fn context_menu(&mut self, menu: Menu, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.session.read(cx).viewer.dialog().is_some() {
            return;
        }
        self.cursor = None;
        self.menu_scroll = ScrollHandle::new();
        self.menu = Some(Popup {
            menu,
            position,
            parent: None,
        });
        cx.notify();
    }

    fn copy_path(&mut self, path: Option<&std::path::Path>, cx: &mut Context<Self>) {
        if let Some(path) = path.or_else(|| self.session.read(cx).viewer.current(self.preview)) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                path.to_string_lossy().into_owned(),
            ));
            self.session.update(cx, |app, cx| {
                app.viewer.copied_path(self.preview);
                cx.notify();
            });
        }
        self.menu = None;
        self.cursor = None;
        cx.notify();
    }

    fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        self.menu = None;
        self.cursor = None;
        self.session.update(cx, |app, cx| {
            app.viewer.dispatch(action);
            cx.notify();
        });
    }

    fn bars(&self) -> Option<BarHeights> {
        (!self.fullscreen || self.reveal || self.menu.is_some() || self.cursor.is_some())
            .then(|| BarHeights::for_window(self.preview))
    }

    fn on_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
        dialog_scroll: Option<&ScrollHandle>,
    ) {
        let stroke = &event.keystroke;
        let key = stroke.key.to_ascii_lowercase();
        if self.session.read(cx).viewer.dialog().is_some() {
            if let Some(handle) = dialog_scroll
                && self
                    .session
                    .read(cx)
                    .viewer
                    .dialog()
                    .is_some_and(|d| d.picker().is_none())
                && controls::scroll_dialog(handle, &key)
            {
                cx.notify();
                cx.stop_propagation();
                return;
            }
            self.session.update(cx, |app, cx| {
                app.viewer.dialog_key(self.preview, &key);
                cx.notify();
            });
            cx.stop_propagation();
            return;
        }
        let modifiers = stroke.modifiers;
        let ctrl = modifiers.control || modifiers.platform;
        let menu_y = px(BarHeights::for_window(self.preview).menu_y());
        if let Some(menu) = Menu::shortcut(&key, ctrl, modifiers.shift, modifiers.alt, self.preview)
        {
            let anchor = if menu == Menu::Recent {
                gpui::point(px(8.), menu_y)
            } else {
                let size = window.viewport_size();
                gpui::point(size.width / 2., size.height / 2.)
            };
            self.context_menu(menu, anchor, cx);
            cx.stop_propagation();
            return;
        }
        if matches!(key.as_str(), "left" | "escape")
            && let Some(popup) = self.menu
            && let Some(parent) = popup.parent
        {
            self.context_menu(parent, popup.position, cx);
            self.cursor = Some(Command::Show(popup.menu));
            cx.stop_propagation();
            return;
        }
        if self.menu.is_some() || self.cursor.is_some() || key == "tab" {
            let viewer = &self.session.read(cx).viewer;
            let menu = self.menu.map(|p| p.menu);
            let items = match menu {
                Some(m) => viewer.menu(m, self.preview),
                None => viewer.toolbar(
                    self.preview,
                    frame::available(
                        window,
                        self.custom_frame && !self.fullscreen,
                        viewer.theme(),
                    ),
                ),
            };
            let pos = self
                .menu
                .map_or(gpui::point(px(100.), menu_y), |p| p.position);
            let nav = navigate_focused(&items, menu, self.cursor.as_ref(), &key, modifiers.shift);
            self.cursor = None;
            cx.notify();
            let handled = nav != Navigation::Pass;
            match nav {
                Navigation::Focus(index) => {
                    self.cursor = index.map(|i| items[i].command.clone());
                    if let Some(i) = index
                        && menu.is_some()
                    {
                        self.menu_scroll.scroll_to_item(i);
                    }
                }
                Navigation::Activate(cmd) => {
                    self.activate(cmd, pos, cx);
                    if let Some(popup) = self.menu {
                        self.cursor = self
                            .session
                            .read(cx)
                            .viewer
                            .menu(popup.menu, self.preview)
                            .into_iter()
                            .find(|item| item.enabled)
                            .map(|item| item.command);
                    }
                }
                Navigation::Dismiss => self.menu = None,
                Navigation::Pass => {}
            }
            if handled {
                cx.stop_propagation();
                return;
            }
        }
        if ctrl && key == "c" && !modifiers.alt && !modifiers.shift {
            self.copy_path(None, cx);
            cx.stop_propagation();
            return;
        }
        self.session.update(cx, |app, cx| {
            if self.preview {
                let mouse = window.mouse_position();
                let size = window.viewport_size();
                let bars = self.bars();
                let y = f32::from(mouse.y) - bars.map_or(0., |bar| bar.toolbar);
                let height = f32::from(size.height) - bars.map_or(0., BarHeights::total);
                let over = window.is_window_hovered()
                    && (0.0..height).contains(&y)
                    && (px(0.)..size.width).contains(&mouse.x);
                app.viewer
                    .set_preview_pointer(over.then_some([mouse.x.into(), y]));
            }
            if app
                .viewer
                .key(&key, ctrl, modifiers.shift, modifiers.alt, self.preview)
            {
                cx.notify();
                cx.stop_propagation();
            }
        });
    }
}

impl Render for PhotoWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.preview {
            self.session.update(cx, |app, _| app.viewer.poll_preview());
        }
        let viewer = &self.session.read(cx).viewer;
        if self.preview && !viewer.has_preview() {
            return div().id("window").size_full();
        }
        let theme = viewer.theme();
        let palette = theme.palette();
        let title = viewer.title(self.preview);
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
        let fullscreen = self.preview && viewer.fullscreen();
        if fullscreen != self.fullscreen {
            self.fullscreen = fullscreen;
            self.reveal = false;
            if fullscreen != window.is_fullscreen() {
                window.toggle_fullscreen();
            }
        }
        let bars = self.bars();
        let bar = bars.is_some();
        if bar || viewer.dialog().is_some() {
            self.hide_cursor = None;
            #[cfg(target_os = "linux")]
            {
                self.hidden_cursor = None;
            }
        } else if self.hide_cursor.is_none() {
            self.reset_cursor_timer(window, cx);
        }
        let size = window.viewport_size();
        let width = frame::available(window, self.custom_frame && !self.fullscreen, theme);
        let surface = self.surface(size, bars, palette, window, cx);
        let dialog_scroll = self
            .session
            .read(cx)
            .viewer
            .dialog()
            .filter(|d| d.preview == self.preview)
            .map(|d| d.title())
            .map(|title| {
                window
                    .use_keyed_state(title, cx, |_, _| ScrollHandle::new())
                    .read(cx)
                    .clone()
            });
        let viewer = &self.session.read(cx).viewer;
        if !viewer.dialog().is_some_and(|d| d.rows().is_some()) {
            self.sheet_drag = None;
            self.sheet = Default::default();
        }
        let dialog = viewer
            .dialog()
            .map(|d| self.modal(d, palette, size, dialog_scroll.as_ref(), cx));
        let root = div()
            .id("window")
            .role(Role::Application)
            .aria_label(self.title.clone())
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .track_focus(&self.focus)
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.text))
            .text_size(px(14.))
            .on_key_down(cx.listener(move |this, event, window, cx| {
                this.on_key(event, window, cx, dialog_scroll.as_ref());
            }))
            .when(!self.preview, |root| {
                root.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    if let Some(path) = paths.paths().iter().find(|path| accepts_drop(path)) {
                        this.dispatch(Action::Open(path.clone()), cx);
                    }
                }))
            })
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if event.dragging() {
                        if let Some(drag) = &mut this.drag {
                            let action = drag.action(event.position);
                            this.dispatch(action, cx);
                        }
                        return;
                    }
                    this.drag = None;
                    if !this.fullscreen {
                        return;
                    }
                    this.reset_cursor_timer(window, cx);
                    if let Some(reveal) = reveal_bars(event.position.y.into())
                        && reveal != this.reveal
                    {
                        this.reveal = reveal;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    let menu = if this.preview {
                        Menu::Context
                    } else {
                        Menu::Background
                    };
                    this.context_menu(menu, event.position, cx);
                }),
            );
        root.when(bar, |root| {
            root.child(self.toolbar(width, palette, window, cx))
        })
        .child(surface)
        .when(bar, |root| root.child(self.footer(palette, cx)))
        .when(
            self.custom_frame && !self.fullscreen && !window.is_maximized(),
            |root| root.child(frame::frame(size, theme)),
        )
        .when_some(self.menu, |root, menu| {
            root.child(self.popup(menu, size, palette, cx))
        })
        .children(dialog)
    }
}

fn main() -> std::io::Result<()> {
    let viewer = Viewer::new()?;
    let platform = gpui_platform::current_platform(false);
    gpui::Application::with_platform(platform.clone()).run(move |cx| launch(viewer, platform, cx));
    Ok(())
}
