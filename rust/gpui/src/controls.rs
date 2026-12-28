use gpui::{
    Animation, AnimationExt, Context, Div, MouseButton, Pixels, Point, Role, ScrollHandle, Size,
    Window, anchored, div, img, point, prelude::*, px, relative, rgb,
};
use imageviewer_core::{
    icons,
    layout::BarHeights,
    theme::Theme,
    viewer::{Action, Command, Menu, focus_index},
};

use super::{PhotoWindow, frame};

#[derive(Clone, Copy)]
pub(super) struct Popup {
    pub menu: Menu,
    pub parent: Option<Menu>,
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
    theme: Theme,
) -> gpui::Img {
    img(cache.get(svg, theme, |mut rgba| {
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
                let parent = self.menu.map(|popup| popup.menu);
                self.context_menu(menu, position, cx);
                if let Some(popup) = &mut self.menu {
                    popup.parent = parent;
                }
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
        let theme = viewer.theme();
        let custom = self.custom_frame && !self.fullscreen;
        let xp = theme == Theme::Xp;
        let mac = theme == Theme::Mac;
        let compact = self.preview && width < 570.;
        let mut controls = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .when(xp, |s| s.gap(px(2.)));
        if custom {
            let allowed = window.window_controls();
            let (label, icon) = if window.is_maximized() {
                ("还原", icons::RESTORE)
            } else {
                ("最大化", icons::MAXIMIZE)
            };
            let button = |label: &'static str, svg| {
                frame::window_button(theme, svg == icons::CLOSE)
                    .id(label)
                    .role(Role::Button)
                    .aria_label(label)
                    .child(image(&self.icons, svg, theme).size(px(if mac {
                        14.
                    } else if xp {
                        16.
                    } else {
                        20.
                    })))
                    .tooltip(move |_, cx| cx.new(|_| Tip(label.into(), palette)).into())
            };
            let close = || button("关闭", icons::CLOSE).on_click(|_, w, _| w.remove_window());
            if mac {
                controls = controls.child(close());
            }
            if allowed.minimize {
                controls = controls.child(
                    button("最小化", icons::MINIMIZE).on_click(|_, w, _| w.minimize_window()),
                );
            }
            if allowed.maximize {
                controls = controls.child(button(label, icon).on_click(|_, w, _| w.zoom_window()));
            }
            if !mac {
                controls = controls.child(close());
            }
        }
        let spacer = || {
            div().flex_1().h_full().when(!self.fullscreen, |space| {
                space.on_mouse_down(MouseButton::Left, |event, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
            })
        };
        let mut trailing = false;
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
            .px(px(7.))
            .gap(px(1.))
            .when(compact, |bar| bar.gap_0())
            .bg(frame::title(theme))
            .when(xp, |bar| {
                bar.text_color(rgb(0xffffff))
                    .font_weight(gpui::FontWeight::BOLD)
            });
        let mut controls = custom.then_some(controls);
        if mac {
            bar = bar.children(controls.take());
        }
        for (i, tool) in tools.into_iter().enumerate() {
            if tool.command == Command::Label {
                bar = bar.child(
                    div()
                        .id("position")
                        .role(Role::Label)
                        .aria_value(tool.label.clone())
                        .text_size(px(13.))
                        .px_1()
                        .when(!self.preview, |title| {
                            title.on_mouse_down(MouseButton::Left, |e, w, _| {
                                if e.click_count == 2 {
                                    w.zoom_window()
                                } else {
                                    w.start_window_move()
                                }
                            })
                        })
                        .truncate()
                        .child(tool.label),
                );
                continue;
            }
            if !trailing && matches!(tool.command, Command::Copy(_)) {
                bar = bar.child(spacer());
                trailing = true;
            }
            let mut button = control(if xp { 0x3476df } else { palette.raised })
                .id(("tool", i))
                .role(Role::Button)
                .aria_label(tool.label.clone())
                .px(px(if compact { 4. } else { 6. }))
                .border_2()
                .border_color(gpui::transparent_black())
                .when(tool.checked, |b| {
                    b.bg(rgb(if xp {
                        0x3476df
                    } else if mac {
                        0xb4b4b4
                    } else {
                        palette.raised
                    }))
                    .border_color(rgb(if xp {
                        0x91b7ff
                    } else {
                        palette.border
                    }))
                })
                .active(move |s| s.bg(rgb(if xp { 0x083aa9 } else { palette.border })))
                .when(self.menu.is_none() && focus == Some(i), |b| {
                    b.aria_active_descendant().border_color(rgb(palette.accent))
                });
            if let Command::Show(menu) = &tool.command {
                button = button.aria_expanded(self.menu.is_some_and(|popup| popup.menu == *menu));
            }
            if let Some(svg) = tool.icon {
                button = button
                    .child(image(&self.icons, svg, theme).size(px(20.)))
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
        if !trailing {
            bar = bar.child(spacer());
        }
        bar.children(controls)
    }

    pub(super) fn footer(&self, p: Palette, cx: &Context<Self>) -> impl IntoElement + use<> {
        let viewer = &self.session.read(cx).viewer;
        let status = viewer.status(self.preview);
        let detail = viewer.status_detail(self.preview);
        let tip = viewer.status_tip(self.preview);
        let progress = viewer.scan_progress().filter(|_| !self.preview);
        div()
            .id("status")
            .when(viewer.theme() == Theme::Mac, |bar| {
                bar.bg(frame::gradient(0xd9d9d9, 0xb6b6b6))
            })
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
        let items = self.session.read(cx).viewer.menu(popup.menu, self.preview);
        let focus = self
            .cursor
            .as_ref()
            .and_then(|cmd| focus_index(&items, cmd));
        let theme = self.session.read(cx).viewer.theme();
        let panel = div()
            .id("menu")
            .role(Role::Menu)
            .max_h(size.height - px(56.))
            .w(px(if popup.menu == Menu::Recent {
                340.
            } else {
                210.
            }))
            .p(px(if theme.is_classic() { 2. } else { 4. }))
            .bg(rgb(match theme {
                Theme::Xp => 0xffffff,
                Theme::Mac => 0xfafafa,
                _ => palette.surface,
            }))
            .border_1()
            .border_color(rgb(palette.border))
            .when(!theme.is_classic(), |s| s.rounded_md())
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
                let button = div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .px_2()
                    .cursor_pointer()
                    .id(("option", i))
                    .h(px(30.))
                    .when(item.separator_before, |b| {
                        b.mt(px(3.)).border_t_1().border_color(rgb(palette.border))
                    })
                    .when(!theme.is_classic(), |b| b.rounded_md())
                    .when(item.enabled, |b| {
                        b.hover(move |s| {
                            s.bg(rgb(palette.accent)).text_color(rgb(palette.on_accent))
                        })
                    })
                    .role(Role::MenuItem)
                    .aria_label(item.label.clone())
                    .when(focus == Some(i), |b| {
                        b.aria_active_descendant()
                            .bg(rgb(palette.accent))
                            .text_color(rgb(palette.on_accent))
                    })
                    .child(div().flex_1().truncate().child(item.label))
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

fn shortcut_row(
    (scope, action, keys): imageviewer_core::viewer::shortcuts::Row,
    p: Palette,
) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(px(32.))
        .px(px(10.))
        .py(px(4.))
        .gap(px(5.))
        .child(div().flex_1().min_w_0().child(action))
        .children(
            imageviewer_core::viewer::shortcuts::keycaps(keys).map(|key| {
                div()
                    .flex_shrink_0()
                    .when(scope != "鼠标操作", |key| {
                        key.bg(rgb(p.raised))
                            .border_1()
                            .border_color(rgb(p.border))
                            .rounded(px(4.))
                            .min_w(px(24.))
                            .px(px(6.))
                            .text_center()
                            .text_size(px(13.))
                            .line_height(px(20.))
                    })
                    .child(key)
            }),
        )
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
        let mut layer = div()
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
        let theme = self.session.read(cx).viewer.theme();
        let title = div()
            .flex()
            .items_center()
            .h(px(34.))
            .px_2()
            .gap_2()
            .bg(frame::title(theme))
            .when(theme == Theme::Xp, |t| t.text_color(rgb(0xffffff)))
            .child(
                div()
                    .flex_1()
                    .when(theme == Theme::Mac, |t| t.text_center())
                    .child(dialog.title()),
            );
        let close = frame::window_button(theme, true)
            .id("close-dialog")
            .role(Role::Button)
            .aria_label("关闭")
            .child(
                image(&self.icons, icons::CLOSE, theme).size(px(if theme == Theme::Mac {
                    14.
                } else {
                    16.
                })),
            )
            .on_click(cx.listener(|this, _, _, cx| this.dispatch(Action::Respond(false), cx)));
        let mut panel = div()
            .id("dialog")
            .role(Role::Dialog)
            .aria_label(dialog.title())
            .flex()
            .flex_col()
            .gap_2()
            .border_1()
            .border_color(rgb(if theme == Theme::Xp {
                0x0a50ce
            } else {
                p.border
            }))
            .bg(rgb(p.surface))
            .child(
                title
                    .when(theme == Theme::Mac, |t| t.flex_row_reverse())
                    .child(close),
            );
        let mut body = div()
            .id("dialog-body")
            .overflow_y_scroll()
            .track_scroll(scroll)
            .pr_2();
        if let Some(picker) = dialog.picker() {
            let item_button = |i, item: imageviewer_core::picker::Item| {
                let action = item.action;
                control(if item.selected { p.accent } else { p.raised })
                    .id(("picker", i))
                    .role(Role::Button)
                    .aria_label(item.label.clone())
                    .h(px(28.))
                    .when(item.selected, |b| {
                        b.bg(rgb(p.accent)).text_color(rgb(p.on_accent))
                    })
                    .child(div().truncate().child(item.label))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.dispatch(Action::Pick(action), cx)),
                    )
            };
            let nav = picker.navigation();
            let count = nav.len();
            panel = panel
                .w(px(600.).min(size.width - px(24.)))
                .child(div().mx_3().truncate().child(picker.heading()))
                .child(
                    div()
                        .mx_3()
                        .flex()
                        .gap_1()
                        .children(nav.into_iter().enumerate().map(|(i, t)| item_button(i, t))),
                );
            body = body.h(px(280.).min(size.height - px(190.))).children(
                picker
                    .rows()
                    .enumerate()
                    .map(|(i, t)| item_button(i + count, t)),
            );
        } else if let Some(rows) = dialog.rows() {
            let window = [size.width.into(), size.height.into()];
            let b = self.sheet.bounds(window);
            panel = panel
                .absolute()
                .left(px(b.x))
                .top(px(b.y))
                .w(px(b.width))
                .h(px(b.height));
            let resize = move |this: &mut Self, position: Point<Pixels>, cx: &mut Context<Self>| {
                if let Some((start, edge, initial)) = this.sheet_drag {
                    let delta = position - start;
                    this.sheet = initial.resize(edge, [delta.x.into(), delta.y.into()], window);
                    cx.notify();
                }
            };
            let finish = move |this: &mut Self,
                               event: &gpui::MouseUpEvent,
                               _: &mut Window,
                               cx: &mut Context<Self>| {
                resize(this, event.position, cx);
                this.sheet_drag = None;
            };
            layer = layer
                .on_mouse_up(MouseButton::Left, cx.listener(finish))
                .on_mouse_up_out(MouseButton::Left, cx.listener(finish))
                .on_mouse_move(
                    cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                        if event.dragging() {
                            resize(this, event.position, cx);
                        } else {
                            this.sheet_drag = None;
                        }
                    }),
                );
            body = body
                .when(theme.is_classic(), |b| b.bg(rgb(0xffffff)))
                .h(px((b.height - 92.).max(1.)))
                .children(
                    imageviewer_core::viewer::shortcuts::grouped(rows)
                        .enumerate()
                        .map(|(i, (first, row))| {
                            let (scope, action, keys) = row;
                            div()
                                .flex_shrink_0()
                                .when(first, |group| {
                                    group.child(
                                        div()
                                            .bg(rgb(p.raised))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .px(px(10.))
                                            .line_height(px(32.))
                                            .child(scope),
                                    )
                                })
                                .child(
                                    shortcut_row(row, p)
                                        .when(theme == Theme::Mac && i % 2 == 1, |r| {
                                            r.bg(rgb(0xedf3fc))
                                        })
                                        .id(("shortcut", i))
                                        .role(Role::Label)
                                        .aria_value(format!("{scope} {action} {keys}")),
                                )
                        }),
                );
        } else {
            panel = panel.w(px(440.).min(size.width - px(24.)));
            body = body.max_h(size.height - px(120.));
            if let Some(value) = dialog.interval_input() {
                body = body.child("每张图片显示的秒数（0.1 至 60）").child(
                    div()
                        .id("interval-input")
                        .role(Role::TextInput)
                        .aria_label("播放间隔（秒）")
                        .aria_value(value.to_owned())
                        .p_2()
                        .mt_2()
                        .border_1()
                        .border_color(rgb(p.accent))
                        .bg(rgb(p.raised))
                        .child(format!("{value}│")),
                );
            } else {
                let prompt = dialog.body();
                body = body
                    .role(Role::Label)
                    .aria_value(prompt.clone())
                    .child(prompt);
            }
        }
        let layer = layer.child(
            panel
                .child(
                    div()
                        .relative()
                        .mx_3()
                        .child(body)
                        .child(scroll_indicator(scroll.clone(), p)),
                )
                .child(row.mx_3().mb_2()),
        );
        if dialog.rows().is_none() {
            return layer;
        }
        let b = self.sheet.bounds([size.width.into(), size.height.into()]);
        layer.children(b.zones().map(|(edge, z)| {
            use gpui::CursorStyle::*;
            let cursor = match edge {
                [0, _] => ResizeUpDown,
                [_, 0] => ResizeLeftRight,
                [x, y] if x == y => ResizeUpLeftDownRight,
                _ => ResizeUpRightDownLeft,
            };
            div()
                .absolute()
                .left(px(z.x))
                .top(px(z.y))
                .w(px(z.width))
                .h(px(z.height))
                .cursor(cursor)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.sheet_drag = Some((e.position, edge, b));
                        cx.stop_propagation();
                    }),
                )
        }))
    }
}
