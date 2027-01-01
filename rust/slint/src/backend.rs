#![forbid(unsafe_code)]

use crate::{Choice, Colors, Entry, Prompt, Response, Screen, SheetRect, Shortcut, Tile};
use imageviewer_core::{
    icons,
    layout::{BarHeights, SCROLLBAR},
    media::Band,
    platform::accepts_drop,
    theme::Theme,
    viewer::{
        Action, Card, Command, GalleryDrag, Menu, Navigation, Tool, Viewer, focus_index,
        navigate_controls, shortcuts,
    },
};
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, VecModel,
    platform::Key,
    winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{
            event::{ElementState, MouseButton, WindowEvent},
            keyboard::ModifiersState,
        },
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Duration,
};

impl From<shortcuts::Bounds> for SheetRect {
    fn from(b: shortcuts::Bounds) -> Self {
        Self {
            left: b.x,
            top: b.y,
            w: b.width,
            h: b.height,
        }
    }
}

impl From<SheetRect> for shortcuts::Bounds {
    fn from(r: SheetRect) -> Self {
        Self {
            x: r.left,
            y: r.top,
            width: r.w,
            height: r.h,
        }
    }
}

fn icon(cache: &icons::Cache<Image>, svg: &'static [u8], theme: Theme) -> Image {
    cache.get(svg, theme, |rgba| {
        Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
            &rgba,
            icons::SIZE,
            icons::SIZE,
        ))
    })
}

fn colors(theme: Theme) -> Colors {
    let p = theme.palette();
    let color = |v: u32| slint::Color::from_argb_encoded(0xff000000 | v);
    Colors {
        xp: theme == Theme::Xp,
        mac: theme == Theme::Mac,
        scrollbar: color(p.scrollbar),
        surface: color(p.surface),
        raised: color(p.raised),
        text: color(p.text),
        muted: color(p.muted),
        border: color(p.border),
        accent: color(p.accent),
        on_accent: color(p.on_accent),
    }
}

fn entries(items: &[Tool], icons: &icons::Cache<Image>, theme: Theme) -> ModelRc<Entry> {
    ModelRc::new(VecModel::from_iter(items.iter().map(|item| {
        let icon = item
            .icon
            .map(|svg| icon(icons, svg, theme))
            .unwrap_or_default();
        Entry {
            label: item.label.as_str().into(),
            submenu: matches!(item.command, Command::Show(_)),
            checked: item.checked,
            separator: item.separator_before,
            label_only: item.command == Command::Label,
            icon,
            has_icon: item.icon.is_some(),
            enabled: item.enabled,
        }
    })))
}

#[derive(Default)]
struct Controls {
    modifiers: Cell<ModifiersState>,
    pointer: Cell<Option<[f32; 2]>>,
    tools: RefCell<Vec<Tool>>,
    options: RefCell<Vec<Tool>>,
    menu: Cell<Option<Menu>>,
    icons: icons::Cache<Image>,
}

impl Controls {
    fn preview_pointer(&self, ui: &Screen) -> Option<[f32; 2]> {
        let [x, y] = self.pointer.get()?;
        let y = y - ui.get_canvas_top();
        ((0.0..ui.get_view_width()).contains(&x) && (0.0..ui.get_view_height()).contains(&y))
            .then_some([x, y])
    }

    fn command(&self) -> bool {
        let mods = self.modifiers.get();
        if cfg!(target_os = "macos") {
            mods.super_key()
        } else {
            mods.control_key()
        }
    }

    fn show(&self, ui: &Screen, v: &Viewer, menu: Menu, anchor: [f32; 2]) {
        let options = v.menu(menu, ui.get_preview());
        ui.set_options(entries(&options, &self.icons, v.theme()));
        self.options.replace(options);
        self.menu.set(Some(menu));
        ui.set_menu_x(anchor[0]);
        ui.set_menu_y(anchor[1]);
        ui.set_cursor_index(-1);
        ui.set_menu_open(true);
    }
}

fn key_name(text: &str) -> String {
    if text == " " {
        return "space".into();
    }
    let special = [
        (Key::Tab, "tab"),
        (Key::Backtab, "tab"),
        (Key::LeftArrow, "left"),
        (Key::RightArrow, "right"),
        (Key::UpArrow, "up"),
        (Key::DownArrow, "down"),
        (Key::Return, "enter"),
        (Key::Backspace, "backspace"),
        (Key::Home, "home"),
        (Key::End, "end"),
        (Key::Escape, "escape"),
        (Key::PageUp, "pageup"),
        (Key::PageDown, "pagedown"),
        (Key::Delete, "delete"),
        (Key::F5, "f5"),
        (Key::F10, "f10"),
        (Key::F11, "f11"),
    ];
    for (key, name) in special {
        if text.starts_with(char::from(key)) {
            return name.into();
        }
    }
    text.to_lowercase()
}

struct Controller {
    timer: std::rc::Weak<slint::Timer>,
    viewer: RefCell<Viewer>,
    dirty: Cell<bool>,
    windows_changed: Cell<bool>,
    clipboard: RefCell<Option<arboard::Clipboard>>,
}

impl Controller {
    fn wake(&self) {
        self.schedule(Duration::from_millis(2));
    }

    fn schedule(&self, delay: Duration) {
        if let Some(timer) = self.timer.upgrade() {
            if !timer.running() {
                timer.set_interval(delay);
                timer.restart();
            } else if timer.interval() > delay {
                timer.set_interval(delay);
            }
        }
    }

    fn act(&self, action: Action) {
        self.viewer.borrow_mut().dispatch(action);
        self.dirty.set(true);
        self.wake();
    }

    fn copy_path(
        &self,
        preview: bool,
        path: Option<&std::path::Path>,
    ) -> Result<(), arboard::Error> {
        let mut viewer = self.viewer.borrow_mut();
        let Some(path) = path.or_else(|| viewer.current(preview)) else {
            return Ok(());
        };
        let mut clipboard = self.clipboard.borrow_mut();
        let target = match clipboard.as_mut() {
            Some(target) => target,
            None => clipboard.insert(arboard::Clipboard::new()?),
        };
        target.set_text(path.to_string_lossy().into_owned())?;
        viewer.copied_path(preview);
        self.dirty.set(true);
        self.wake();
        Ok(())
    }

    fn activate(&self, ui: &Screen, controls: &Controls, cmd: Command) {
        let nested = ui.get_menu_open();
        let anchor = if nested {
            [ui.get_menu_x(), ui.get_menu_y()]
        } else {
            controls.pointer.get().unwrap_or([8., ui.get_canvas_top()])
        };
        ui.set_cursor_index(-1);
        ui.set_menu_open(false);
        match cmd {
            Command::Run(a) => self.act(a),
            Command::Copy(path) => {
                if let Err(e) = self.copy_path(ui.get_preview(), path.as_deref()) {
                    eprintln!("复制路径失败，{e}");
                }
            }
            Command::Show(menu) => {
                controls.show(ui, &self.viewer.borrow(), menu, anchor);
                if nested {
                    ui.set_cursor_index(0);
                }
            }
            Command::Label => {}
        }
    }

    fn connect_gallery(self: &Rc<Self>, screen: &Screen) {
        screen.set_track_width(SCROLLBAR);
        let drag = Rc::new(Cell::new(None::<GalleryDrag>));
        let start = drag.clone();
        let app = self.clone();
        screen.on_gallery_press(move |track, y| {
            let scroll = app.viewer.borrow().gallery_scroll();
            if track {
                let (gesture, page) = scroll.map(|bar| bar.press(y)).unwrap_or_default();
                start.set(gesture);
                if let Some(action) = page {
                    app.act(action);
                }
            } else {
                start.set(scroll.map(|bar| bar.pan(y)));
                app.act(Action::Select(None));
            }
        });
        let app = self.clone();
        screen.on_gallery_move(move |y| {
            if let Some(gesture) = drag.get() {
                app.act(gesture.action(y));
            }
        });
    }

    fn connect(self: &Rc<Self>, screen: &Screen, preview: bool, controls: Rc<Controls>) {
        if preview {
            screen.set_cursor_hide_delay(
                imageviewer_core::layout::CURSOR_HIDE_DELAY.as_millis() as i64
            );
            let weak = screen.as_weak();
            screen.on_cursor_visible(move |visible| {
                if let Some(ui) = weak.upgrade() {
                    ui.window()
                        .with_winit_window(|native| native.set_cursor_visible(visible));
                }
            });
        } else {
            self.connect_gallery(screen);
        }
        let app = self.clone();
        screen.on_resize(move || app.wake());
        screen.on_resize_zone(|rect, i| {
            shortcuts::Bounds::from(rect)
                .zones()
                .nth(i as usize)
                .map(|(_, zone)| zone.into())
                .unwrap_or_default()
        });
        screen.on_sheet_bounds(|rect, w, h, i, dx, dy| {
            let panel = if rect.w > 0. {
                let b = shortcuts::Bounds::from(rect);
                let edge = b.zones().nth(i as usize).map_or([0, 0], |(edge, _)| edge);
                b.resize(edge, [dx, dy], [w, h])
            } else {
                shortcuts::Panel::default()
            };
            panel.bounds([w, h]).into()
        });
        let app = self.clone();
        screen.on_pick(move |index| {
            let input = app
                .viewer
                .borrow()
                .dialog()
                .and_then(|d| d.picker())
                .and_then(|picker| {
                    picker
                        .navigation()
                        .into_iter()
                        .chain(picker.rows())
                        .nth(index as usize)
                        .map(|item| item.action)
                });
            if let Some(input) = input {
                app.act(Action::Pick(input));
            }
        });
        let app = self.clone();
        screen.on_answer(move |alt| app.act(Action::Respond(alt)));
        let app = self.clone();
        screen.on_edit_interval(move |value| app.viewer.borrow_mut().set_interval_input(&value));
        let weak = screen.as_weak();
        screen.on_drag_window(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().with_winit_window(|native| {
                    let _ = native.drag_window();
                });
            }
        });
        let weak = screen.as_weak();
        screen.on_minimize(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_minimized(true);
            }
        });
        let app = self.clone();
        screen.on_close_window(move || {
            if preview {
                app.act(Action::Close);
            } else {
                let _ = slint::quit_event_loop();
            }
        });
        let weak = screen.as_weak();
        screen.on_maximize(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_maximized(!ui.window().is_maximized());
            }
        });
        let app = self.clone();
        let buttons = controls.clone();
        let weak = screen.as_weak();
        screen.on_tool(move |i, menu| {
            let Some(ui) = weak.upgrade() else { return };
            let items = if menu {
                &buttons.options
            } else {
                &buttons.tools
            };
            let choice = items
                .borrow()
                .get(i as usize)
                .filter(|t| t.enabled)
                .map(|t| t.command.clone());
            if let Some(cmd) = choice {
                app.activate(&ui, &buttons, cmd);
            }
        });
        let app = self.clone();
        let buttons = controls.clone();
        let weak = screen.as_weak();
        screen.on_context_menu(move |index| {
            if let Some(ui) = weak.upgrade() {
                let menu = if ui.get_preview() {
                    Menu::Context
                } else if let Ok(i) = usize::try_from(index) {
                    app.act(Action::SelectContext(i));
                    Menu::Context
                } else {
                    Menu::Background
                };
                buttons.show(
                    &ui,
                    &app.viewer.borrow(),
                    menu,
                    buttons.pointer.get().unwrap_or([8., 8.]),
                );
            }
        });
        let app = self.clone();
        screen.on_select(move |i, open| {
            app.act(if open {
                Action::Preview(i as usize)
            } else {
                Action::Select(Some(i as usize))
            })
        });
        let app = self.clone();
        screen.on_toggle_fit(move |x, y| app.act(Action::ToggleFit([x, y])));
        let app = self.clone();
        screen.on_pan(move |x, y| app.act(Action::Pan(x, y)));
        let app = self.clone();
        let wheel = controls.clone();
        screen.on_wheel(move |dx, delta, x, y| {
            if preview && delta == 0. && dx != 0. {
                app.act(Action::Pan(dx, 0.));
            } else if delta != 0. {
                if !preview {
                    app.act(Action::Scroll(delta));
                } else if wheel.command() {
                    app.act(Action::ZoomAt(1.2_f32.powf(-delta / 60.), [x, y]));
                } else if wheel.modifiers.get().shift_key() {
                    app.act(Action::Pan(-delta, 0.));
                } else if !wheel.modifiers.get().is_empty() {
                    app.act(Action::Pan(0., -delta));
                } else {
                    app.act(Action::Wheel(delta));
                }
            }
        });
        let app = self.clone();
        let ui = screen.as_weak();
        let native = controls.clone();
        screen.on_key(move |text| {
            let ctrl = controls.command();
            let shift = controls.modifiers.get().shift_key();
            let alt = controls.modifiers.get().alt_key();
            let Some(ui) = ui.upgrade() else {
                return false;
            };
            let key = key_name(&text);
            if app.viewer.borrow_mut().dialog_key(preview, &key) {
                app.dirty.set(true);
                app.wake();
                return true;
            }
            if let Some(menu) = Menu::shortcut(&key, ctrl, shift, alt, preview) {
                let anchor = if menu == Menu::Recent {
                    [8., ui.get_canvas_top() + 8.]
                } else {
                    [ui.get_view_width() / 2., ui.get_view_height() / 2.]
                };
                controls.show(&ui, &app.viewer.borrow(), menu, anchor);
                return true;
            }
            if ui.get_menu_open() || ui.get_cursor_index() >= 0 || key == "tab" {
                let menu = controls.menu.get().filter(|_| ui.get_menu_open());
                let focus = usize::try_from(ui.get_cursor_index()).ok();
                let items = if menu.is_some() {
                    &controls.options
                } else {
                    &controls.tools
                };
                let nav = navigate_controls(&items.borrow(), menu, focus, &key, shift);
                match nav {
                    Navigation::Focus(i) => {
                        ui.set_cursor_index(i.map_or(-1, |ix| ix as i32));
                        return true;
                    }
                    Navigation::Activate(cmd) => {
                        app.activate(&ui, &controls, cmd);
                        return true;
                    }
                    Navigation::Dismiss => {
                        ui.set_menu_open(false);
                        ui.set_cursor_index(-1);
                        return true;
                    }
                    Navigation::Pass => ui.set_cursor_index(-1),
                }
            }
            if ctrl && !shift && !alt && key == "c" {
                app.activate(&ui, &controls, Command::Copy(None));
                return true;
            }
            let mut viewer = app.viewer.borrow_mut();
            if preview {
                viewer.set_preview_pointer(controls.preview_pointer(&ui));
            }
            let handled = viewer.key(&key, ctrl, shift, alt, preview);
            if handled {
                app.dirty.set(true);
                app.wake();
            }
            handled
        });
        let app = self.clone();
        let weak = screen.as_weak();
        #[cfg(target_os = "linux")]
        let restore_geometry = Cell::new(None);
        #[cfg(target_os = "linux")]
        let mut zoom_lines = imageviewer_core::platform::X11Wheel::default();
        let drop_handled = Cell::new(false);
        let first_resize = Cell::new(true);
        let mut opening_preview = !preview && self.viewer.borrow().has_preview();
        screen.window().on_winit_window_event(move |window, event| {
            if matches!(event, WindowEvent::RedrawRequested) && std::mem::take(&mut opening_preview)
            {
                app.schedule(Duration::ZERO);
            }
            if !matches!(event, WindowEvent::DroppedFile(_)) {
                drop_handled.set(false);
            }
            if let WindowEvent::CursorMoved { position, .. } = event
                && let Some(ui) = weak.upgrade()
            {
                let pos = position.to_logical::<f32>(window.scale_factor().into());
                native.pointer.set(Some([pos.x, pos.y]));
                if ui.get_immersive() {
                    ui.invoke_pointer_moved();
                    if let Some(show) = imageviewer_core::layout::reveal_bars(pos.y) {
                        ui.set_reveal(show);
                    }
                }
            }
            if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_))
                && let Ok(mut viewer) = app.viewer.try_borrow_mut()
            {
                window.with_winit_window(|native| {
                    if preview && viewer.fullscreen() {
                        #[cfg(target_os = "linux")]
                        restore_geometry.set(Some(*viewer.geometry(true)));
                        return;
                    }
                    if native.fullscreen().is_some() || native.is_minimized() == Some(true) {
                        return;
                    }
                    let scale = native.scale_factor();
                    if matches!(event, WindowEvent::Resized(_))
                        && first_resize.replace(false)
                        && !native.is_maximized()
                        && let Some(monitor) = native.current_monitor()
                    {
                        let bounds = monitor.size();
                        let size = native.inner_size();
                        if size.width > bounds.width || size.height > bounds.height {
                            let w = size.width.min(bounds.width);
                            let h = size.height.min(bounds.height);
                            let mut origin = monitor.position();
                            origin.x += ((bounds.width - w) / 2) as i32;
                            origin.y += ((bounds.height - h) / 2) as i32;
                            native.set_outer_position(origin);
                            let _ = native.request_inner_size(
                                slint::winit_030::winit::dpi::PhysicalSize::new(w, h),
                            );
                        }
                    }
                    #[cfg(target_os = "linux")]
                    if let Some(saved) = restore_geometry.get() {
                        if !matches!(event, WindowEvent::Resized(_)) {
                            return;
                        }
                        restore_geometry.set(None);
                        if !saved.maximized && !native.is_maximized() {
                            if let Some(pos) = saved.position {
                                imageviewer_core::platform::x11::restore_outer_position(
                                    native,
                                    scale as f32,
                                    pos,
                                );
                            }
                            if let Some([w, h]) = saved.size {
                                let size = slint::winit_030::winit::dpi::LogicalSize::new(w, h)
                                    .to_physical::<u32>(scale);
                                if native.inner_size() != size {
                                    let _ = native.request_inner_size(size);
                                    return;
                                }
                            }
                        }
                    }
                    let size = native.inner_size().to_logical::<f32>(scale);
                    let pos = native
                        .outer_position()
                        .ok()
                        .map(|p| p.to_logical::<f32>(scale));
                    viewer.geometry(preview).record(
                        [size.width, size.height],
                        pos.map(|p| [p.x, p.y]),
                        native.is_maximized(),
                    );
                });
            }
            #[cfg(target_os = "linux")]
            if preview
                && native.command()
                && let WindowEvent::MouseWheel {
                    delta: slint::winit_030::winit::event::MouseScrollDelta::LineDelta(_, dy),
                    ..
                } = event
                && let Some(point) = native.pointer.get()
                && window
                    .with_winit_window(imageviewer_core::platform::x11::window_id)
                    .flatten()
                    .is_some()
                && imageviewer_core::platform::x11::wheel_buttons_only()
                && zoom_lines.duplicate(point, *dy, std::time::Instant::now())
            {
                return EventResult::PreventDefault;
            }
            let action = match event {
                // Alt+F4 切换焦点时可能只有修饰键状态更新，没有对应的松键事件。
                WindowEvent::ModifiersChanged(modifiers) => {
                    #[cfg(target_os = "linux")]
                    if native.modifiers.get() != modifiers.state() {
                        zoom_lines = Default::default();
                    }
                    native.modifiers.set(modifiers.state());
                    return EventResult::Propagate;
                }
                WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::Focused(_) => {
                    app.windows_changed.set(true);
                    app.wake();
                    return EventResult::Propagate;
                }
                WindowEvent::DroppedFile(path)
                    if !preview && !drop_handled.get() && accepts_drop(path) =>
                {
                    drop_handled.set(true);
                    Action::Open(path.clone())
                }
                WindowEvent::CursorLeft { .. } => {
                    native.pointer.set(None);
                    return EventResult::Propagate;
                }
                WindowEvent::PinchGesture { delta, .. }
                    if preview && delta.is_finite() && *delta != 0. =>
                {
                    let factor = 1. + (*delta as f32).max(-0.5);
                    match weak.upgrade().and_then(|ui| native.preview_pointer(&ui)) {
                        Some(point) => Action::ZoomAt(factor, point),
                        None => Action::Zoom(factor),
                    }
                }
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Back,
                    ..
                } if preview => Action::Previous,
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Forward,
                    ..
                } if preview => Action::Next,
                _ => return EventResult::Propagate,
            };
            app.act(action);
            EventResult::PreventDefault
        });
        let app = self.clone();
        screen.window().on_close_requested(move || {
            if preview {
                app.act(Action::Close);
            } else {
                let _ = slint::quit_event_loop();
            }
            CloseRequestResponse::HideWindow
        });
    }
}

fn image_rows(tile: &mut Tile, rows: u32, viewport: f32, scale: f32) -> std::ops::Range<u32> {
    tile.row_count = rows as i32;
    if rows <= 4096 {
        return 0..rows;
    }

    // Slint 的软件渲染器只能表示 4096 以内的纹理偏移，先跳过视口上方的整行。
    let first = ((-tile.top / tile.h * rows as f32) as u32).min(rows - 1);
    tile.image_top = tile.h * first as f32 / rows as f32;
    tile.image_height -= tile.image_top;
    let mut count = rows - first;
    let top = (tile.top + tile.image_top) * scale;
    let full = (((tile.top + tile.h) * scale).round() - top.round()) as u32;
    // 输出高度取 256 的倍数，裁剪前后 Slint 的 8 位小数采样步长相同。
    let band = ((viewport * scale - top).ceil() as u32)
        .checked_next_multiple_of(256)
        .unwrap_or(full);
    if band > 0 && band < full {
        let n = (u64::from(count) * u64::from(band) / u64::from(full)) as u32;
        if n > 0 {
            count = n;
            tile.image_height = band as f32 / scale;
        }
    }
    let start = first / 512 * 512;
    tile.first_row = (first - start) as i32;
    tile.row_count = count as i32;
    start..(first + count).next_multiple_of(512).min(rows)
}

// 在整图坐标中裁剪，再换算到局部纹理。等待补全时只绘制已经解码的部分。
fn band_rows(
    tile: &mut Tile,
    rows: std::ops::Range<u32>,
    band: Band,
) -> Option<std::ops::Range<u32>> {
    let first = rows.start + tile.first_row as u32;
    let end = first + tile.row_count as u32;
    let start = first.max(band.first);
    let stop = end.min(band.end);
    if stop <= start {
        return None;
    }
    if start != first || stop != end {
        let step = tile.image_height / tile.row_count as f32;
        tile.image_top += (start - first) as f32 * step;
        tile.image_height = (stop - start) as f32 * step;
        tile.row_count = (stop - start) as i32;
    }
    tile.first_row = (start - rows.start.max(band.first)) as i32;
    Some(rows.start.saturating_sub(band.first)..rows.end.min(band.end) - band.first)
}

struct Window {
    controls: Rc<Controls>,
    screen: Screen,
    preview: bool,
    size: (f32, f32),
    covered: bool,
    theme: Option<Theme>,
    images: HashMap<(u64, u32, u32), Image>,
    tiles: Rc<VecModel<Tile>>,
}

impl Window {
    fn new(app: &Rc<Controller>, preview: bool) -> Result<Self, slint::PlatformError> {
        let screen = Screen::new()?;
        screen.set_preview(preview);
        let heights = BarHeights::for_window(preview);
        screen.set_toolbar_height(heights.toolbar);
        screen.set_status_height(heights.status);
        let controls = Rc::new(Controls::default());
        app.connect(&screen, preview, controls.clone());
        let tiles = Rc::new(VecModel::default());
        screen.set_tiles(tiles.clone().into());
        Ok(Self {
            controls,
            screen,
            preview,
            size: (0., 0.),
            covered: false,
            theme: None,
            images: HashMap::new(),
            tiles,
        })
    }

    fn covers(&self, gallery: &Self) -> bool {
        let bounds = |window: &Self| {
            window
                .screen
                .window()
                .with_winit_window(|native| {
                    if window.preview && !native.has_focus() {
                        return None;
                    }
                    let pos = native.inner_position().ok()?;
                    let size = native.inner_size();
                    let (x, y) = (i64::from(pos.x), i64::from(pos.y));
                    Some((x, y, x + i64::from(size.width), y + i64::from(size.height)))
                })
                .flatten()
        };
        let (Some((left, top, right, bottom)), Some((x, y, x2, y2))) =
            (bounds(self), bounds(gallery))
        else {
            return false;
        };
        left <= x && top <= y && right >= x2 && bottom >= y2
    }

    fn redraw_now(&self) {
        // Slint 在 X11 上默认等一个刷新周期。
        self.screen
            .window()
            .with_winit_window(|w| w.request_redraw());
    }

    fn set_tiles(&mut self, cards: Vec<Card>) {
        let scale = self.screen.window().scale_factor();
        let mut visible = HashMap::with_capacity(cards.len());
        let gallery_ready = !self.preview && cards.iter().all(|card| card.image.is_some());
        let mut redraw = false;
        let tiles: Vec<_> = cards
            .into_iter()
            .map(|c| {
                let mut tile = Tile {
                    index: c.index as i32,
                    left: c.x,
                    top: c.y,
                    w: c.w,
                    h: c.h,
                    selected: c.selected && !self.preview,
                    label: c.name.into(),
                    path: c.path.into(),
                    placeholder: c.placeholder.into(),
                    image_height: c.h,
                    ..Default::default()
                };
                if let Some(picture) = c.image {
                    let rgba = &picture.pixels;
                    let total = c.band.map_or(picture.height(), |band| band.full);
                    let rows = image_rows(&mut tile, total, self.size.1, scale);
                    let rows = if let Some(band) = c.band {
                        let Some(local) = band_rows(&mut tile, rows, band) else {
                            return tile;
                        };
                        local
                    } else {
                        rows
                    };
                    let key = (picture.id, rows.start, rows.end);
                    let h = rows.end - rows.start;
                    tile.pixels = self.images.remove(&key).unwrap_or_else(|| {
                        redraw |= gallery_ready || (self.preview && picture.still);
                        let stride = rgba.width() as usize * 4;
                        Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
                            &picture.as_ref()
                                [rows.start as usize * stride..rows.end as usize * stride],
                            rgba.width(),
                            h,
                        ))
                    });
                    visible.insert(key, tile.pixels.clone());
                }
                tile
            })
            .collect();
        self.images = visible;
        if redraw {
            self.redraw_now();
        }
        if tiles.len() != self.tiles.row_count() {
            self.tiles.set_vec(tiles);
        } else {
            for (i, tile) in tiles.into_iter().enumerate() {
                if self.tiles.row_data(i).as_ref() != Some(&tile) {
                    self.tiles.set_row_data(i, tile);
                }
            }
        }
    }

    fn refresh(&mut self, viewer: &mut Viewer, dirty: bool) -> Result<(), slint::PlatformError> {
        // 窗口首次显示前 Slint 可能只提供最小尺寸。先显示再读取实际画布。
        if !self.screen.window().is_visible() {
            let saved = *viewer.geometry(self.preview);
            let window = self.screen.window();
            if let Some([x, y]) = saved.position {
                window.set_position(slint::LogicalPosition::new(x, y));
            }
            self.screen.show()?;
            if let Some([w, h]) = saved.size {
                window.set_size(slint::LogicalSize::new(w, h));
            }
            window.set_maximized(saved.maximized);
        }
        if self.preview && viewer.take_preview_focus() {
            self.screen.window().with_winit_window(|native| {
                native.set_minimized(false);
                native.focus_window();
            });
        }
        let size = (self.screen.get_view_width(), self.screen.get_view_height());
        if !dirty && self.size == size {
            return Ok(());
        }
        let theme = viewer.theme();
        let reserved = match theme {
            Theme::Mac => 80.,
            Theme::Xp => 106.,
            _ => 130.,
        };
        let tools = viewer.toolbar(self.preview, size.0 - reserved);
        if *self.controls.tools.borrow() != tools || self.theme != Some(theme) {
            if !self.screen.get_menu_open()
                && let Ok(i) = usize::try_from(self.screen.get_cursor_index())
            {
                let previous = self.controls.tools.borrow();
                let focus = previous
                    .get(i)
                    .and_then(|item| focus_index(&tools, &item.command));
                self.screen.set_cursor_index(focus.map_or(-1, |i| i as i32));
            }
            self.screen
                .set_tools(entries(&tools, &self.controls.icons, theme));
            let split = tools
                .iter()
                .position(|item| matches!(item.command, Command::Copy(_)))
                .unwrap_or(tools.len());
            self.screen.set_split(split as i32);
            self.controls.tools.replace(tools);
        }
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            self.screen.set_colors(colors(theme));
            let window_icon = |svg| icon(&self.controls.icons, svg, theme);
            self.screen.set_minimize_icon(window_icon(icons::MINIMIZE));
            self.screen.set_close_icon(window_icon(icons::CLOSE));
        }
        let maximize = if self.screen.window().is_maximized() {
            icons::RESTORE
        } else {
            icons::MAXIMIZE
        };
        self.screen
            .set_maximize_icon(icon(&self.controls.icons, maximize, theme));
        self.screen.set_prompt(match viewer.dialog() {
            Some(d) if d.preview == self.preview => {
                let rows = d.rows().map(|rows| {
                    ModelRc::new(VecModel::from_iter(shortcuts::grouped(rows).map(
                        |(first, (scope, action, keys))| Shortcut {
                            heading: if first {
                                scope.into()
                            } else {
                                Default::default()
                            },
                            action: action.into(),
                            mouse: scope == "鼠标操作",
                            keys: ModelRc::new(VecModel::from_iter(
                                shortcuts::keycaps(keys).map(Into::into),
                            )),
                        },
                    )))
                });
                let choice = |item: imageviewer_core::picker::Item| Choice {
                    label: item.label.into(),
                    selected: item.selected,
                };
                Prompt {
                    navigation: d
                        .picker()
                        .map(|p| {
                            ModelRc::new(VecModel::from_iter(
                                p.navigation().into_iter().map(choice),
                            ))
                        })
                        .unwrap_or_default(),
                    choices: d
                        .picker()
                        .map(|p| ModelRc::new(VecModel::from_iter(p.rows().map(choice))))
                        .unwrap_or_default(),
                    blocked: true,
                    title: d.title().into(),
                    interval: d.interval_input().is_some(),
                    body: d
                        .interval_input()
                        .map_or_else(|| d.body().into(), Into::into),
                    rows: rows.unwrap_or_default(),
                    buttons: ModelRc::new(VecModel::from_iter(d.buttons().iter().copied().map(
                        |(alternate, label)| Response {
                            alternate,
                            label: label.into(),
                        },
                    ))),
                    alternate: d.alternate,
                }
            }
            Some(_) => Prompt {
                blocked: true,
                ..Default::default()
            },
            None => Prompt::default(),
        });
        if !self.preview {
            if let Some(title) = viewer.welcome() {
                self.screen.set_welcome_title(title.into());
                self.screen
                    .set_welcome_hint(imageviewer_core::theme::OPEN_HINT.into());
                self.screen
                    .set_welcome_icon(icon(&self.controls.icons, icons::IMAGE, theme));
            } else {
                self.screen.set_welcome_title(Default::default());
            }
        }
        if self.preview {
            viewer.poll_preview();
        }
        self.screen.set_caption(viewer.title(self.preview).into());
        if self.preview {
            let full = viewer.fullscreen();
            if self.screen.get_immersive() != full {
                self.screen.set_reveal(false);
            }
            self.screen.set_immersive(full);
            if full != self.screen.window().is_fullscreen() {
                // Slint 在全屏期间启用系统边框。让 X11 先恢复无边框，再还原窗口坐标。
                #[cfg(target_os = "linux")]
                if !full {
                    self.screen.window().with_winit_window(|native| {
                        if imageviewer_core::platform::x11::window_id(native).is_some() {
                            native.set_decorations(false);
                            native.set_fullscreen(None);
                        }
                    });
                }
                self.screen.window().set_fullscreen(full);
            }
        }
        self.size = (self.screen.get_view_width(), self.screen.get_view_height());
        let (w, h) = self.size;
        if !self.covered && w > 0. && h > 0. {
            let cards = if self.preview {
                viewer.preview_or_thumbnail(w, h).into_iter().collect()
            } else {
                let cards = viewer.gallery(w, h);
                let scroll = viewer.gallery_scroll();
                self.screen.set_thumb_top(scroll.map_or(0., |bar| bar.top));
                self.screen
                    .set_thumb_length(scroll.map_or(0., |bar| bar.length));
                self.screen
                    .set_scan_progress(viewer.scan_progress().unwrap_or(-1.));
                cards
            };
            self.set_tiles(cards);
        }
        self.screen
            .set_detail(viewer.status_detail(self.preview).into());
        self.screen.set_status(viewer.status(self.preview).into());
        self.screen
            .set_status_tip(viewer.status_tip(self.preview).into());
        if self.preview {
            self.screen
                .set_preview_message(viewer.preview_message().into());
        }
        Ok(())
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let timer = Rc::new(slint::Timer::default());
    let app = Rc::new(Controller {
        timer: Rc::downgrade(&timer),
        viewer: RefCell::new(Viewer::new()?),
        dirty: Cell::new(true),
        windows_changed: Cell::new(true),
        clipboard: RefCell::default(),
    });
    app.viewer.borrow_mut().enable_selection_prefetch();
    let mut gallery = Window::new(&app, false)?;
    let wake = gallery.screen.as_weak();
    app.viewer.borrow_mut().watch_updates(move || {
        let _ = wake.upgrade_in_event_loop(|screen| screen.invoke_resize());
    });
    let mut preview: Option<Window> = None;
    gallery.refresh(&mut app.viewer.borrow_mut(), true)?;

    let state = app.clone();
    timer.start(slint::TimerMode::SingleShot, Duration::ZERO, move || {
        let mut viewer = app.viewer.borrow_mut();
        if viewer.has_preview() && !gallery.screen.window().has_winit_window() {
            return;
        }
        let updates = viewer.tick(preview.as_ref().is_some_and(|w| w.screen.get_menu_open()));
        let dirty = app.dirty.replace(false);
        // 完全遮挡时仍更新选中项和标题，等图库露出后再按最新位置请求缩略图。
        let was_covered = gallery.covered;
        if app.windows_changed.replace(false) || !viewer.has_preview() {
            gallery.covered =
                viewer.has_preview() && preview.as_ref().is_some_and(|w| w.covers(&gallery));
        }
        let revealed = was_covered && !gallery.covered;
        if let Err(error) = gallery
            .refresh(&mut viewer, dirty || updates.gallery || revealed)
            .and_then(|_| {
                if !viewer.has_preview() {
                    if let Some(window) = preview.take() {
                        window.screen.hide()?;
                        if revealed {
                            // 返回图库时，已缓存的缩略图也需要绘制最新的选中位置。
                            gallery.redraw_now();
                        }
                    }
                    return Ok(());
                }
                let window = match &mut preview {
                    Some(window) => window,
                    None => preview.insert(Window::new(&app, true)?),
                };
                window.refresh(&mut viewer, dirty || updates.preview)
            })
        {
            eprintln!("窗口更新失败，{error}");
            let _ = slint::quit_event_loop();
        }
        if app.dirty.get() {
            app.wake();
        } else if viewer.busy() {
            app.schedule(Duration::from_millis(20));
        }
    });
    let result = slint::run_event_loop();
    state.viewer.borrow().save();
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_textures_keep_global_coordinates_while_scrolling_both_ways() {
        let band = Band {
            first: 2050,
            end: 4090,
            full: 8192,
        };
        for first in [0, 1536, 2050, 2701, 3500, 4090, 7168] {
            let mut tile = Tile {
                top: -(first as f32),
                h: 8192.,
                image_height: 8192.,
                ..Default::default()
            };
            let rows = image_rows(&mut tile, band.full, 800., 1.);
            let local = band_rows(&mut tile, rows, band);
            let start = first.max(band.first);
            let end = (first + 1024).min(band.end);
            if start >= end {
                assert!(local.is_none());
                continue;
            }
            let local = local.unwrap();
            assert_eq!(local.start + tile.first_row as u32 + band.first, start);
            assert_eq!(tile.row_count as u32, end - start);
            assert_eq!(tile.image_top, start as f32);
            assert_eq!(tile.image_height, (end - start) as f32);
            assert!(local.end <= band.end - band.first);
        }
    }

    #[test]
    fn tall_tiles_cover_the_viewport_at_the_original_sampling_step() {
        for rows in [4097, 5813, 8192] {
            for h in [5357., 12667., 25000.] {
                for scale in [1., 1.25, 1.5, 2.] {
                    for top in [16., 0., -710., -2019.5, -4096., 800. - h, 1. - h] {
                        let mut tile = Tile {
                            top,
                            h,
                            image_height: h,
                            ..Default::default()
                        };
                        let uploaded = image_rows(&mut tile, rows, 800., scale);
                        let first = uploaded.start + tile.first_row as u32;
                        let count = tile.row_count as u32;
                        assert!(tile.first_row >= 0 && tile.row_count > 0);
                        assert!(first + count <= uploaded.end && uploaded.end <= rows);
                        assert_eq!(first, (-top / h * rows as f32) as u32);
                        let y = (top + tile.image_top) * scale;
                        let bottom = ((top + h) * scale).round();
                        let end = (y + tile.image_height * scale).round();
                        assert!(end >= bottom.min(800. * scale));
                        assert_eq!(
                            count * 256 / (end - y.round()) as u32,
                            (rows - first) * 256 / (bottom - y.round()) as u32
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn nearby_scroll_positions_reuse_the_same_slice_of_a_long_image() {
        let upload = |top| {
            let mut tile = Tile {
                top,
                h: 16384.,
                image_height: 16384.,
                ..Default::default()
            };
            image_rows(&mut tile, 8192, 800., 1.)
        };
        let rows = upload(-12000.);
        assert!(rows.start > 4096 && rows.len() <= 1024);
        assert_eq!(upload(-12020.), rows);
        assert_ne!(upload(-13600.), rows);
    }
}
