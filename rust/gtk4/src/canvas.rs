use gtk4::{gdk, glib, graphene::Rect, prelude::*, subclass::prelude::*};
use imageviewer_core::{
    layout::SCROLLBAR,
    theme::Theme,
    viewer::{Card, GalleryScroll},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub(super) queue: std::cell::OnceCell<super::super::Queue>,
        pub cards: RefCell<Vec<Card>>,
        pub theme: Cell<Option<Theme>>,
        pub scroll: Cell<Option<GalleryScroll>>,
        pub textures: RefCell<HashMap<u64, gdk::MemoryTexture>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "ImageViewerCanvas";
        type Type = super::Canvas;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for Canvas {}
    impl WidgetImpl for Canvas {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            if let Some(queue) = self.queue.get() {
                queue.send(super::super::Event::Resize);
            }
        }

        fn query_tooltip(&self, x: i32, y: i32, keyboard: bool, tip: &gtk4::Tooltip) -> bool {
            if keyboard {
                return false;
            }
            let canvas = self.obj();
            let Some(card) = canvas
                .card_at(x as f64, y as f64)
                .filter(|c| !c.path.is_empty())
            else {
                return false;
            };
            tip.set_text(Some(&card.path));
            tip.set_tip_area(&gdk::Rectangle::new(
                card.x as i32,
                card.y as i32,
                card.w as i32,
                card.h as i32,
            ));
            true
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let textures = self.textures.borrow();
            let p = self.theme.get().unwrap_or(Theme::Light).palette();
            let color = |rgb: u32| {
                let [_, r, g, b] = rgb.to_be_bytes();
                gdk::RGBA::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.)
            };
            for card in self.cards.borrow().iter() {
                let (x, y, w, h) = (card.x, card.y, card.w, card.h);
                if card.selected {
                    snapshot
                        .append_color(&color(p.accent), &Rect::new(x - 3., y - 3., w + 6., h + 6.));
                }
                let bounds = Rect::new(x, y, w, h);
                if let Some(pic) = &card.image {
                    snapshot.append_texture(&textures[&pic.id], &bounds);
                } else {
                    snapshot.append_color(&color(p.raised), &bounds);
                    if !card.placeholder.is_empty() {
                        let layout = self.obj().create_pango_layout(Some(card.placeholder));
                        let (tw, th) = layout.pixel_size();
                        if tw as f32 <= w && th as f32 <= h {
                            snapshot.save();
                            snapshot.translate(&gtk4::graphene::Point::new(
                                x + (w - tw as f32) * 0.5,
                                y + (h - th as f32) * 0.5,
                            ));
                            snapshot.append_layout(&layout, &color(p.muted));
                            snapshot.restore();
                        }
                    }
                }
            }
            if let Some(scroll) = self.scroll.get() {
                let bounds = Rect::new(
                    self.obj().width() as f32 - SCROLLBAR + 2.,
                    scroll.top,
                    SCROLLBAR - 4.,
                    scroll.length,
                );
                snapshot.push_rounded_clip(&gtk4::gsk::RoundedRect::from_rect(bounds, 3.));
                snapshot.append_color(&color(p.scrollbar), &bounds);
                snapshot.pop();
            }
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk4::Widget, @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Canvas {
    pub(super) fn create(queue: super::Queue) -> Self {
        let canvas: Self = glib::Object::new();
        let _ = canvas.imp().queue.set(queue);
        canvas.set_focusable(true);
        canvas.set_overflow(gtk4::Overflow::Hidden);
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        canvas
    }

    fn card_at(&self, x: f64, y: f64) -> Option<std::cell::Ref<'_, Card>> {
        let (x, y) = (x as f32, y as f32);
        std::cell::Ref::filter_map(self.imp().cards.borrow(), |cards| {
            cards
                .iter()
                .find(|c| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h)
        })
        .ok()
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        self.card_at(x, y).map(|c| c.index)
    }

    pub fn scroll(&self) -> Option<GalleryScroll> {
        self.imp().scroll.get()
    }

    pub fn in_scrollbar(&self, x: f64) -> bool {
        self.scroll().is_some() && x as f32 >= self.width() as f32 - SCROLLBAR
    }

    pub fn update(&self, cards: Vec<Card>, theme: Theme, scroll: Option<GalleryScroll>) {
        self.imp().theme.set(Some(theme));
        self.imp().scroll.set(scroll);
        let mut textures = self.imp().textures.borrow_mut();
        *textures = cards
            .iter()
            .filter_map(|c| c.image.as_ref())
            .map(|pic| {
                let texture = textures.remove(&pic.id).unwrap_or_else(|| {
                    let (w, h) = pic.pixels.dimensions();
                    gdk::MemoryTexture::new(
                        w as i32,
                        h as i32,
                        gdk::MemoryFormat::R8g8b8a8,
                        &glib::Bytes::from_owned(pic.clone()),
                        4 * w as usize,
                    )
                });
                (pic.id, texture)
            })
            .collect();
        self.imp().cards.replace(cards);
        self.queue_draw();
    }
}
