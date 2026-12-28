use std::{collections::HashMap, sync::Arc};

use gpui::{
    Context, MouseButton, MouseDownEvent, NavigationDirection, ObjectFit, Pixels, Point,
    RenderImage, ScrollEvent, Size, Window, div, img, prelude::*, px, rgb,
};
use imageviewer_core::layout::{BarHeights, SCROLLBAR};
use imageviewer_core::viewer::{Action, Card, GalleryDrag, Menu, Picture};

use super::{Palette, PhotoWindow, controls::Tip};

pub(super) enum Drag {
    Preview(Point<Pixels>),
    Gallery(GalleryDrag),
}

impl Drag {
    pub fn action(&mut self, position: Point<Pixels>) -> Action {
        match self {
            Self::Preview(previous) => {
                let delta = position - std::mem::replace(previous, position);
                Action::Pan(delta.x.into(), delta.y.into())
            }
            Self::Gallery(drag) => drag.action(f32::from(position.y) - BarHeights::GALLERY.toolbar),
        }
    }
}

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
                    .tooltip(move |_, cx| cx.new(|_| Tip(card.path.clone(), palette)).into())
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
                            this.dispatch(Action::SelectContext(index), cx);
                            this.context_menu(Menu::Context, event.position, cx);
                        }),
                    )
            })
            .when(
                card.image.is_none() && card.h >= 24. && !card.placeholder.is_empty(),
                |tile| {
                    tile.flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(palette.muted))
                        .child(card.placeholder)
                },
            )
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
        size: Size<Pixels>,
        bars: Option<BarHeights>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = f32::from(size.width);
        let height = (f32::from(size.height) - bars.map_or(0., BarHeights::total)).max(1.);
        let top = bars.map_or(0., |b| b.toolbar);
        let local = move |p: Point<Pixels>| [f32::from(p.x), f32::from(p.y) - top];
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
        let scroll = if self.preview {
            None
        } else {
            self.session.read(cx).viewer.gallery_scroll()
        };
        self.textures.visible(&cards, window);
        let empty = cards.is_empty() || self.preview && cards[0].image.is_none();
        div()
            .relative()
            .flex_shrink_0()
            .overflow_hidden()
            .w_full()
            .h(px(height))
            .bg(rgb(palette.surface))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let line_height = if this.preview { 60. / 3. } else { 32. };
                let delta = event.delta.pixel_delta(px(line_height));
                let dy = f32::from(delta.y);
                if dy == 0. {
                    if this.preview && delta.x != px(0.) {
                        this.dispatch(Action::Pan(delta.x.into(), 0.), cx);
                    }
                    return;
                }
                let action = if !this.preview {
                    Action::Scroll(-dy)
                } else if event.modifiers.control || event.modifiers.secondary(cx) {
                    Action::ZoomAt(1.2_f32.powf(dy / 60.), local(event.position))
                } else if event.modifiers.modified() {
                    Action::Pan(delta.x.into(), dy)
                } else {
                    Action::Wheel(-dy)
                };
                this.dispatch(action, cx);
            }))
            .when(!self.preview, |canvas| {
                canvas.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        let [x, y] = local(event.position);
                        if let Some(scroll) = scroll {
                            if x >= width - SCROLLBAR {
                                let (drag, action) = scroll.press(y);
                                this.drag = drag.map(Drag::Gallery);
                                if let Some(action) = action {
                                    this.dispatch(action, cx);
                                }
                                return;
                            }
                            this.drag = Some(Drag::Gallery(scroll.pan(y)));
                        }
                        this.dispatch(Action::Select(None), cx);
                    }),
                )
            })
            .when(self.preview, |canvas| {
                canvas
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.drag = Some(Drag::Preview(event.position));
                            if event.click_count == 2 {
                                this.dispatch(Action::ToggleFit(local(event.position)), cx);
                            }
                        }),
                    )
                    .on_pinch(cx.listener(move |this, event: &gpui::PinchEvent, _, cx| {
                        let factor = (1.0_f32 + event.delta).clamp(0.5, 2.);
                        this.dispatch(Action::ZoomAt(factor, local(event.position)), cx);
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
            .when_some(scroll, |canvas, scroll| {
                canvas.child(
                    div()
                        .absolute()
                        .right(px(2.))
                        .top(px(scroll.top))
                        .w(px(SCROLLBAR - 4.))
                        .h(px(scroll.length))
                        .rounded_full()
                        .bg(rgb(palette.scrollbar))
                        .hover(move |style| style.bg(rgb(palette.accent))),
                )
            })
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
                                v.theme(),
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
                        area.child(if self.preview {
                            v.preview_message()
                        } else {
                            v.status(false)
                        })
                    },
                )
            })
    }
}
