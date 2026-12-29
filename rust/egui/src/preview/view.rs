use eframe::egui::{
    Color32, ColorImage, Context, Mesh, Rect, TextureHandle, TextureId, TextureOptions,
    epaint::Vertex,
};
#[cfg(test)]
use imageviewer_core::view::Change;
pub use imageviewer_core::view::{Mode, View};
use imageviewer_core::{media::RgbaImage, view::Region};

use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct TextureCache {
    recent: Vec<(Weak<RgbaImage>, TextureHandle)>,
}

impl TextureCache {
    pub fn still(&mut self, ctx: &Context, pixels: Arc<RgbaImage>) -> PreviewTexture {
        const LIMIT: usize = 128 << 20;
        let key = Arc::downgrade(&pixels);
        self.recent.retain(|(image, _)| image.strong_count() > 0);
        if let Some(index) = self.recent.iter().position(|(image, _)| image.ptr_eq(&key)) {
            let entry = self.recent.remove(index);
            let texture = PreviewTexture::Single(entry.1.clone());
            self.recent.push(entry);
            return texture;
        }
        let texture = PreviewTexture::load(ctx, pixels, None);
        if let PreviewTexture::Single(handle) = &texture
            && handle.byte_size() <= LIMIT
        {
            let bytes = handle.byte_size();
            while self.recent.len() >= 8
                || self
                    .recent
                    .iter()
                    .map(|(_, t)| t.byte_size())
                    .sum::<usize>()
                    + bytes
                    > LIMIT
            {
                drop(self.recent.remove(0));
            }
            self.recent.push((key, handle.clone()));
        }
        texture
    }
}

pub(super) enum PreviewTexture {
    Single(TextureHandle),
    Large {
        pixels: Arc<RgbaImage>,
        limit: u32,
        cached: Option<(Region, TextureHandle)>,
    },
}

fn color_image(pixels: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )
}

impl PreviewTexture {
    pub fn load(ctx: &Context, pixels: Arc<RgbaImage>, previous: Option<&mut Self>) -> Self {
        let limit = ctx.input(|i| i.max_texture_side).max(1) as u32;
        if pixels.width().max(pixels.height()) > limit {
            return Self::Large {
                pixels,
                limit,
                cached: None,
            };
        }
        let image = color_image(&pixels);
        if let Some(Self::Single(handle)) = previous {
            handle.set(image, TextureOptions::LINEAR);
            Self::Single(handle.clone())
        } else {
            Self::Single(ctx.load_texture("preview", image, TextureOptions::LINEAR))
        }
    }

    // 翻页只保留已绘制的纹理，不保留超大图的原始像素。
    pub fn into_visible(self) -> Option<TextureHandle> {
        match self {
            Self::Single(handle) => Some(handle),
            Self::Large { cached, .. } => cached.map(|(_, handle)| handle),
        }
    }

    pub fn size(&self) -> [usize; 2] {
        match self {
            Self::Single(handle) => handle.size(),
            Self::Large { pixels, .. } => [pixels.width() as usize, pixels.height() as usize],
        }
    }

    pub fn mesh(&mut self, ctx: &Context, view: &View, bounds: Rect, viewport: Rect) -> Mesh {
        match self {
            Self::Single(handle) => mesh(view, handle.id(), bounds),
            Self::Large {
                pixels,
                limit,
                cached,
            } => {
                let (region, dst) = Region::visible(pixels, bounds, viewport, view.uv(), *limit);
                let texture = match cached {
                    Some((previous, handle)) if *previous == region => handle.id(),
                    cache => {
                        let image = color_image(&region.pixels(pixels, *limit));
                        let handle = ctx.load_texture("preview", image, TextureOptions::LINEAR);
                        cache.insert((region, handle)).1.id()
                    }
                };
                mesh(view, texture, dst)
            }
        }
    }
}

fn mesh(view: &View, texture: TextureId, rect: Rect) -> Mesh {
    let mut mesh = Mesh::with_texture(texture);
    let positions = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    mesh.vertices.extend(
        positions
            .into_iter()
            .zip(view.uv())
            .map(|(pos, uv)| Vertex {
                pos,
                uv,
                color: Color32::WHITE,
            }),
    );
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, Vec2, pos2, vec2};

    #[test]
    fn flip_after_rotation_follows_screen_axes() {
        let mut view = View::default();
        let mut mode = Mode::Fit;
        let size = vec2(60., 40.);
        view.change(Change::Right, &mut mode, 1., Vec2::ZERO);
        view.change(Change::Horizontal, &mut mode, 1., Vec2::ZERO);
        assert_eq!(view.size(size), vec2(40., 60.));
        let rect = view.bounds(Rect::from_min_size(Pos2::ZERO, size), view.size(size));
        let mesh = mesh(&view, TextureId::default(), rect);
        for v in mesh.vertices {
            assert_eq!(v.uv, pos2((v.pos.y + 10.) / 60., (v.pos.x - 10.) / 40.));
        }
    }

    #[test]
    fn automatic_zoom_never_enlarges_and_allows_very_tall_images() {
        let mut view = View::default();
        let area = vec2(900., 604.);
        let mut mode = Mode::Fit;
        let tall = vec2(500., 30_000.);
        assert_eq!(view.scale(mode, vec2(20., 20.), area), 1.);
        assert_eq!(view.scale(Mode::Width, tall, area), 1.);
        let scale = view.scale(mode, tall, area);
        assert_eq!(scale, 0.02);
        view.change(Change::Zoom(0.5), &mut mode, scale, Vec2::ZERO);
        assert_eq!(view.scale(mode, tall, area), scale);
        view.change(Change::Zoom(2.), &mut mode, scale, Vec2::ZERO);
        assert_eq!(view.scale(mode, tall, area), 0.04);
        view.change(Change::ToggleSize, &mut mode, 0.04, Vec2::ZERO);
        assert_eq!(view.scale(mode, tall, area), scale);
    }
}
