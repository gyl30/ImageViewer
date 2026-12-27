use std::{collections::HashMap, sync::Arc};

use gpui::{
    Context, MouseButton, MouseDownEvent, NavigationDirection, ObjectFit, RenderImage, ScrollEvent,
    Window, div, img, prelude::*, px, rgb,
};
use imageviewer_core::viewer::{Action, Card, Menu, Picture};

use super::{Palette, PhotoWindow};

#[derive(Default)]
pub(super) struct Textures(HashMap<u64, Arc<RenderImage>>);

impl Textures {
    fn visible(&mut self, cards: &[Card], window: &mut Window) {
        let mut previous = std::mem::take(&mut self.0);
        for picture in cards.iter().filter_map(|card| card.image.as_ref()) {
            self.0.entry(picture.id).or_insert_with(|| {
                previous
                    .remove(&picture.id)
                    .unwrap_or_else(|| texture(picture))
            });
        }
        for image in previous.into_values() {
            let _ = window.drop_image(image);
        }
    }
}

fn texture(picture: &Picture) -> Arc<RenderImage> {
    let mut bgra = (*picture.pixels).clone();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(bgra)]))
}

impl PhotoWindow {
    fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = -f32::from(event.delta.pixel_delta(px(32.)).y);
        if delta == 0. {
            return;
        }
        let action = if !self.preview {
            Action::Scroll(delta)
        } else if event.modifiers.control || event.modifiers.platform {
            Action::Zoom(if delta < 0. { 1.2 } else { 1. / 1.2 })
        } else {
            Action::Wheel(delta)
        };
        self.dispatch(action, cx);
    }

    fn tile(
        &self,
        card: Card,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let index = card.index;
        div()
            .id(("photo", index))
            .absolute()
            .left(px(card.x))
            .top(px(card.y))
            .w(px(card.w))
            .h(px(card.h))
            .overflow_hidden()
            .when(!self.preview, |tile| {
                tile.cursor_pointer()
                    .bg(rgb(palette.raised))
                    .rounded_md()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.dispatch(
                                if event.click_count >= 2 {
                                    Action::Preview(index)
                                } else {
                                    Action::Select(Some(index))
                                },
                                cx,
                            );
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.dispatch(Action::Select(Some(index)), cx);
                            this.context_menu(Menu::Context, event.position, cx);
                        }),
                    )
            })
            .when_some(card.image, |tile, picture| {
                let texture = self.textures.0[&picture.id].clone();
                tile.child(img(texture).size_full().object_fit(ObjectFit::Fill))
            })
            .when(!self.preview && card.selected, |tile| {
                tile.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_md()
                        .border_2()
                        .border_color(rgb(palette.accent)),
                )
            })
    }

    pub(super) fn surface(
        &mut self,
        width: f32,
        height: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cards = self.session.update(cx, |app, _| {
            if self.preview {
                app.viewer.preview(width, height).into_iter().collect()
            } else {
                let cards = app.viewer.gallery(width, height);
                if app.viewer.busy() {
                    let _ = app.wake.try_send(());
                }
                cards
            }
        });
        self.textures.visible(&cards, window);
        let empty = cards.is_empty() || self.preview && cards[0].image.is_none();
        div()
            .relative()
            .flex_shrink_0()
            .overflow_hidden()
            .w_full()
            .h(px(height))
            .bg(rgb(palette.surface))
            .on_scroll(cx.listener(Self::scroll))
            .when(!self.preview, |canvas| {
                canvas.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.dispatch(Action::Select(None), cx);
                    }),
                )
            })
            .when(self.preview, |canvas| {
                canvas
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.drag = Some(event.position);
                            if event.click_count == 2 {
                                this.dispatch(Action::ToggleFit, cx);
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                        if !event.dragging() {
                            this.drag = None;
                        } else if let Some(last) = this.drag.replace(event.position) {
                            let delta = event.position - last;
                            this.dispatch(Action::Pan(delta.x.into(), delta.y.into()), cx);
                        }
                    }))
                    .on_pinch(cx.listener(|this, event: &gpui::PinchEvent, _, cx| {
                        this.dispatch(Action::Zoom((1.0_f32 + event.delta).clamp(0.5, 2.)), cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Navigate(NavigationDirection::Back),
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::Previous, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Navigate(NavigationDirection::Forward),
                        cx.listener(|this, _, _, cx| {
                            this.dispatch(Action::Next, cx);
                        }),
                    )
            })
            .children(cards.into_iter().map(|card| self.tile(card, palette, cx)))
            .when(empty, |canvas| {
                let v = &self.session.read(cx).viewer;
                let area = div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2();
                canvas.child(
                    if !self.preview
                        && let Some((title, button)) = v.welcome()
                    {
                        area.child(
                            super::controls::image(
                                &self.icons,
                                imageviewer_core::icons::IMAGE,
                                v.dark(),
                            )
                            .size(px(42.)),
                        )
                        .child(div().text_size(px(19.)).child(title))
                        .child(
                            div()
                                .text_color(rgb(palette.muted))
                                .child(imageviewer_core::theme::FORMATS_HINT),
                        )
                        .child(
                            div()
                                .id("open-folder")
                                .role(gpui::Role::Button)
                                .aria_label(button)
                                .px_4()
                                .py_2()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(palette.accent))
                                .text_color(rgb(palette.on_accent))
                                .border_2()
                                .border_color(rgb(palette.accent))
                                .hover(move |s| s.border_color(rgb(palette.text)))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.dispatch(Action::Folder, cx)),
                                )
                                .child(button),
                        )
                    } else {
                        area.child(v.status(self.preview))
                    },
                )
            })
    }
}
