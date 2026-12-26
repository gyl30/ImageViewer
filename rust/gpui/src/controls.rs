use gpui::{Context, Div, Pixels, Point, Size, anchored, div, img, point, prelude::*, px, rgb};
use imageviewer_core::{
    icons,
    viewer::{Action, Command, Menu, focus_index},
};

use super::PhotoWindow;

#[derive(Clone, Copy)]
pub(super) struct Popup {
    pub menu: Menu,
    pub position: Point<Pixels>,
}

struct Tip(String);

impl Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(rgb(0x263245))
            .text_color(rgb(0xffffff))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub panel: u32,
    pub canvas: u32,
    pub text: u32,
    hover: u32,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                panel: 0x25272c,
                canvas: 0x17181c,
                text: 0xf1f3fa,
                hover: 0x3d414a,
            }
        } else {
            Self {
                panel: 0xffffff,
                canvas: 0xeff1f5,
                text: 0x232732,
                hover: 0xe5e9f2,
            }
        }
    }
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
            Command::Copy => self.copy_path(cx),
            Command::Show(menu) => {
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
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let viewer = &self.session.read(cx).viewer;
        let tools = viewer.toolbar(self.preview, width);
        let focus = self
            .cursor
            .as_ref()
            .and_then(|cmd| focus_index(&tools, cmd));
        let dark = viewer.dark();
        let mut bar = div()
            .h(px(48.))
            .flex_shrink_0()
            .w_full()
            .flex()
            .items_center()
            .px_3()
            .gap_1()
            .bg(rgb(palette.panel));
        for (i, tool) in tools.into_iter().enumerate() {
            if tool.command == Command::Label {
                bar = bar.child(div().text_size(px(13.)).child(tool.label));
                continue;
            }
            if tool.command == Command::Show(Menu::More) {
                bar = bar.child(div().flex_1());
            }
            let primary = tool.command == Command::Run(Action::Folder);
            let mut button = control(if primary { 0x1b57bf } else { palette.hover })
                .id(("tool", i))
                .when(self.menu.is_none() && focus == Some(i), |b| {
                    b.border_2().border_color(rgb(0x488df1))
                })
                .when(primary, |b| b.bg(rgb(0x2667dc)).text_color(rgb(0xffffff)));
            if let Some(svg) = tool.icon {
                let handle = self.icons.get(svg, dark, |mut rgba| {
                    for pixel in rgba.as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                    }
                    let pixels =
                        image::RgbaImage::from_raw(icons::SIZE, icons::SIZE, rgba).unwrap();
                    std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]))
                });
                button = button
                    .child(img(handle).size(px(20.)))
                    .tooltip(move |_, cx| cx.new(|_| Tip(tool.label.clone())).into());
            } else {
                button = button.child(tool.label);
            }
            if tool.enabled {
                button =
                    button.on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.activate(
                            tool.command.clone(),
                            point(event.position().x - px(20.), px(44.)),
                            cx,
                        );
                    }));
            } else {
                button = button.opacity(0.36).cursor_default();
            }
            bar = bar.child(button);
        }
        bar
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
            .max_h(size.height - px(56.))
            .w(px(270.))
            .p_1()
            .bg(rgb(palette.panel))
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
                let button = control(palette.hover)
                    .id(("option", i))
                    .when(focus == Some(i), |b| b.bg(rgb(palette.hover)))
                    .child(div().truncate().child(item.label))
                    .when(matches!(item.command, Command::Show(_)), |b| b.child("  ›"));
                if item.enabled {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.activate(item.command.clone(), popup.position, cx)
                    }))
                } else {
                    button.opacity(0.45).cursor_default()
                }
            }));
        anchored()
            .position(popup.position)
            .snap_to_window()
            .child(panel)
    }
}
