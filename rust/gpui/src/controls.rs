use gpui::{
    Animation, AnimationExt, Context, Decorations, Div, MouseButton, Pixels, Point, Role,
    ScrollHandle, Size, Window, anchored, div, img, point, prelude::*, px, relative, rgb,
};
use imageviewer_core::{
    icons,
    layout::BarHeights,
    viewer::{Action, Command, Menu, focus_index},
};

use super::PhotoWindow;

#[derive(Clone, Copy)]
pub(super) struct Popup {
    pub menu: Menu,
    pub position: Point<Pixels>,
}

pub(super) struct Tip(pub String, pub Palette);

impl Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(self.1.raised))
            .text_color(rgb(self.1.text))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

pub(super) use imageviewer_core::theme::Palette;

pub(super) fn image(
    cache: &icons::Cache<std::sync::Arc<gpui::RenderImage>>,
    svg: &'static [u8],
    dark: bool,
) -> gpui::Img {
    img(cache.get(svg, dark, |mut rgba| {
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let pixels = image::RgbaImage::from_raw(icons::SIZE, icons::SIZE, rgba).unwrap();
        std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]))
    }))
}

fn control(hover: u32) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(32.))
        .px_2()
        .flex_shrink_0()
        .rounded_md()
        .cursor_pointer()
        .hover(move |style| style.bg(rgb(hover)))
}

impl PhotoWindow {
    pub(super) fn activate(
        &mut self,
        cmd: Command,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.cursor = None;
        match cmd {
            Command::Run(a) => self.dispatch(a, cx),
            Command::Copy(path) => self.copy_path(path.as_deref(), cx),
            Command::Show(menu) => {
                let menu = self
                    .session
                    .update(cx, |app, _| app.viewer.open_menu(menu, self.preview));
                self.menu_scroll = gpui::ScrollHandle::new();
                self.menu = Some(Popup { menu, position });
                cx.notify();
            }
            Command::Label => {}
        }
    }

    pub(super) fn toolbar(
        &self,
        width: f32,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let viewer = &self.session.read(cx).viewer;
        let tools = viewer.toolbar(self.preview, width);
        let focus = self
            .cursor
            .as_ref()
            .and_then(|cmd| focus_index(&tools, cmd));
        let dark = viewer.dark();
        let custom =
            !self.fullscreen && matches!(window.window_decorations(), Decorations::Client { .. });
        let compact = self.preview && custom && width < 620.;
        let heights = BarHeights::for_window(self.preview);
        let mut bar = div()
            .id("toolbar")
            .role(Role::Toolbar)
            .aria_label(if self.preview { "预览" } else { "图库" })
            .h(px(heights.toolbar))
            .flex_shrink_0()
            .w_full()
            .flex()
            .items_center()
            .px_3()
            .gap_1()
            .when(compact, |bar| bar.gap_0().px_1())
            .bg(rgb(palette.surface));
        for (i, tool) in tools.into_iter().enumerate() {
            if tool.command == Command::Label {
                bar = bar.child(
                    div()
                        .id("position")
                        .role(Role::Label)
                        .aria_value(tool.label.clone())
                        .text_size(px(13.))
                        .truncate()
                        .child(tool.label),
                );
                continue;
            }
            if tool.command == Command::Run(Action::Help(false))
                || (self.preview && tool.command == Command::Show(Menu::More))
            {
                bar = bar.child(div().flex_1().h_full().when(!self.fullscreen, |space| {
                    space.on_mouse_down(MouseButton::Left, |event, window, _| {
                        if event.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    })
                }));
            }
            let mut button = control(palette.raised)
                .id(("tool", i))
                .role(Role::Button)
                .aria_label(tool.label.clone())
                .when(compact, |b| b.px(px(2.)))
                .border_2()
                .border_color(gpui::transparent_black())
                .active(move |s| s.bg(rgb(palette.border)))
                .when(self.menu.is_none() && focus == Some(i), |b| {
                    b.aria_active_descendant().border_color(rgb(palette.accent))
                });
            if let Command::Show(menu) = &tool.command {
                button = button.aria_expanded(self.menu.is_some_and(|popup| popup.menu == *menu));
            }
            if let Some(svg) = tool.icon {
                button = button
                    .child(image(&self.icons, svg, dark).size(px(20.)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(tool.label.clone(), palette)).into());
            } else {
                button = button.child(tool.label);
            }
            if tool.enabled {
                button =
                    button.on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.activate(
                            tool.command.clone(),
                            point(event.position().x - px(20.), px(heights.menu_y())),
                            cx,
                        );
                    }));
            } else {
                button = button
                    .aria_description("不可用")
                    .opacity(0.36)
                    .cursor_default();
            }
            bar = bar.child(button);
        }
        if custom {
            let controls = window.window_controls();
            let (label, icon) = if window.is_maximized() {
                ("还原", icons::RESTORE)
            } else {
                ("最大化", icons::MAXIMIZE)
            };
            let button = |label: &'static str, svg| {
                control(palette.raised)
                    .id(label)
                    .role(Role::Button)
                    .aria_label(label)
                    .px(px(6.))
                    .child(image(&self.icons, svg, dark).size(px(18.)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), palette)).into())
            };
            if controls.minimize {
                bar = bar.child(
                    button("最小化", icons::MINIMIZE).on_click(|_, w, _| w.minimize_window()),
                );
            }
            if controls.maximize {
                bar = bar.child(button(label, icon).on_click(|_, w, _| w.zoom_window()));
            }
            bar = bar.child(button("关闭", icons::CLOSE).on_click(|_, w, _| w.remove_window()));
        }
        bar
    }

    pub(super) fn footer(&self, p: Palette, cx: &Context<Self>) -> impl IntoElement + use<> {
        let viewer = &self.session.read(cx).viewer;
        let status = viewer.status(self.preview);
        let detail = viewer.status_detail(self.preview);
        let tip = viewer.status_tip(self.preview);
        let progress = viewer.scan_progress().filter(|_| !self.preview);
        div()
            .id("status")
            .role(Role::Status)
            .aria_label(format!("{status} {detail}"))
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone(), p)).into())
            .flex()
            .items_center()
            .h(px(BarHeights::for_window(self.preview).status))
            .px_3()
            .gap_3()
            .text_size(px(13.))
            .border_t_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(status),
            )
            .when_some(progress, |bar, fraction| {
                let track = div()
                    .w(px(130.))
                    .h(px(6.))
                    .bg(rgb(p.raised))
                    .rounded_full()
                    .overflow_hidden();
                let fill = div().h_full().bg(rgb(p.accent));
                if fraction > 0. {
                    bar.child(track.child(fill.w(relative(fraction))))
                } else {
                    let sweep = Animation::new(std::time::Duration::from_secs(1))
                        .repeat()
                        .with_max_fps(24.);
                    bar.child(track.child(fill.w(relative(0.2)).with_animation(
                        "scan",
                        sweep,
                        |fill, t| fill.left(relative(1.2 * t - 0.2)),
                    )))
                }
            })
            .when(!detail.is_empty(), |bar| {
                bar.child(
                    div()
                        .max_w(relative(0.6))
                        .truncate()
                        .text_ellipsis_middle()
                        .child(detail),
                )
            })
    }

    pub(super) fn popup(
        &self,
        popup: Popup,
        size: Size<Pixels>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let items = self
            .session
            .read(cx)
            .viewer
            .menu(popup.menu, self.preview, size.width.into());
        let focus = self
            .cursor
            .as_ref()
            .and_then(|cmd| focus_index(&items, cmd));
        let panel = div()
            .id("menu")
            .role(Role::Menu)
            .max_h(size.height - px(56.))
            .w(px(270.))
            .p_1()
            .bg(rgb(palette.surface))
            .rounded_lg()
            .shadow_lg()
            .occlude()
            .overflow_y_scroll()
            .track_scroll(&self.menu_scroll)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                this.cursor = None;
                cx.notify();
            }))
            .children(items.into_iter().enumerate().map(|(i, item)| {
                let button = control(palette.raised)
                    .id(("option", i))
                    .role(Role::MenuItem)
                    .aria_label(item.label.clone())
                    .border_2()
                    .border_color(gpui::transparent_black())
                    .when(focus == Some(i), |b| {
                        b.aria_active_descendant()
                            .bg(rgb(palette.raised))
                            .border_color(rgb(palette.accent))
                    })
                    .child(div().truncate().child(item.label))
                    .when(matches!(item.command, Command::Show(_)), |b| b.child("  ›"));
                if item.enabled {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.activate(item.command.clone(), popup.position, cx)
                    }))
                } else {
                    button
                        .aria_description("不可用")
                        .opacity(0.45)
                        .cursor_default()
                }
            }));
        anchored()
            .position(popup.position)
            .snap_to_window()
            .child(panel)
    }
}

pub(super) fn scroll_dialog(scroll: &ScrollHandle, key: &str) -> bool {
    let mut offset = scroll.offset();
    let page = scroll.bounds().size.height;
    offset.y = match key {
        "up" => offset.y + px(28.),
        "down" => offset.y - px(28.),
        "pageup" => offset.y + page,
        "pagedown" => offset.y - page,
        "home" => px(0.),
        "end" => -scroll.max_offset().y,
        _ => return false,
    };
    scroll.set_offset(offset);
    true
}

fn scroll_indicator(scroll: ScrollHandle, p: Palette) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |mut bounds, _, window, _| {
            let overflow = scroll.max_offset().y;
            if overflow > px(0.) {
                let height = bounds.size.height;
                let scale = height / (height + overflow);
                bounds.origin.y -= scroll.offset().y * scale;
                bounds.size.height = height * scale;
                window.paint_quad(gpui::fill(bounds, rgb(p.scrollbar)));
            }
        },
    )
    .absolute()
    .right_0()
    .top_0()
    .h_full()
    .w(px(4.))
}

fn shortcut_row(action: &'static str, keys: &'static str) -> Div {
    div()
        .flex()
        .gap_3()
        .py(px(3.))
        .child(div().w(relative(0.42)).flex_shrink_0().child(action))
        .child(div().flex_1().min_w_0().child(keys))
}

impl PhotoWindow {
    pub(super) fn modal(
        &self,
        dialog: &imageviewer_core::viewer::Dialog,
        p: Palette,
        size: Size<Pixels>,
        scroll: Option<&ScrollHandle>,
        cx: &Context<Self>,
    ) -> Div {
        let layer = div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000066));
        let Some(scroll) = scroll else {
            return layer;
        };
        let mut row = div().flex().justify_end().gap_2();
        for &(alt, label) in dialog.buttons() {
            row = row.child(
                control(p.border)
                    .id(label)
                    .role(Role::Button)
                    .aria_label(label)
                    .bg(rgb(p.raised))
                    .border_2()
                    .border_color(rgb(p.border))
                    .when(alt == dialog.alternate, |button| {
                        button.aria_active_descendant().border_color(rgb(p.accent))
                    })
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.dispatch(Action::Respond(alt), cx)),
                    )
                    .child(label),
            );
        }
        let mut panel = div()
            .id("dialog")
            .role(Role::Dialog)
            .aria_label(dialog.title())
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(rgb(p.surface))
            .child(div().text_size(px(17.)).child(dialog.title()));
        let mut body = div()
            .id("dialog-body")
            .overflow_y_scroll()
            .track_scroll(scroll)
            .pr_2();
        if let Some(rows) = dialog.rows() {
            panel = panel.w(px(600.).min(size.width - px(24.))).child(
                shortcut_row("操作", "快捷键")
                    .text_color(rgb(p.muted))
                    .pr_2()
                    .border_b_1()
                    .border_color(rgb(p.border)),
            );
            body = body
                .max_h(size.height - px(160.))
                .children(rows.enumerate().map(|(i, (action, keys))| {
                    shortcut_row(action, keys)
                        .id(("shortcut", i))
                        .role(Role::Label)
                        .aria_value(format!("{action} {keys}"))
                }));
        } else {
            panel = panel.w(px(440.).min(size.width - px(24.)));
            let prompt = dialog.body();
            body = body
                .role(Role::Label)
                .aria_value(prompt.clone())
                .max_h(size.height - px(120.))
                .child(prompt);
        }
        layer.child(
            panel
                .child(
                    div()
                        .relative()
                        .child(body)
                        .child(scroll_indicator(scroll.clone(), p)),
                )
                .child(row),
        )
    }
}
