use super::{Action, Viewer};

#[derive(Clone, Copy, Debug)]
pub struct GalleryScroll {
    pub top: f32,
    pub length: f32,
    offset: f32,
    page: f32,
    maximum: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct GalleryDrag {
    origin: f32,
    offset: f32,
    scale: f32,
}

impl Viewer {
    pub fn gallery_scroll(&self) -> Option<GalleryScroll> {
        let page = self.viewport.height();
        let maximum = self.layout.height - page;
        if maximum <= 0. || page <= 1. {
            return None;
        }
        let length = (page * page / self.layout.height).clamp(24_f32.min(page * 0.5), page - 0.5);
        let offset = self.viewport.top();
        Some(GalleryScroll {
            top: offset / maximum * (page - length),
            length,
            offset,
            page,
            maximum,
        })
    }
}

impl GalleryScroll {
    pub fn press(self, y: f32) -> (Option<GalleryDrag>, Option<Action>) {
        if y < self.top {
            return (None, Some(Action::Scroll(-self.page)));
        }
        if y > self.top + self.length {
            return (None, Some(Action::Scroll(self.page)));
        }
        let drag = GalleryDrag {
            origin: y,
            offset: self.offset,
            scale: self.maximum / (self.page - self.length),
        };
        (Some(drag), None)
    }

    pub fn pan(self, y: f32) -> GalleryDrag {
        GalleryDrag {
            origin: y,
            offset: self.offset,
            scale: -1.,
        }
    }
}

impl GalleryDrag {
    pub fn action(self, y: f32) -> Action {
        Action::ScrollTo(self.offset + (y - self.origin) * self.scale)
    }
}
