use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

use gpui::RenderImage;
use image::RgbaImage;
use imageviewer_core::viewer::Picture;

const MAX_RECENT: usize = 8;
const MAX_RECENT_BYTES: usize = 64 << 20;

struct Texture {
    source: Weak<RgbaImage>,
    image: Arc<RenderImage>,
}

#[derive(Default)]
pub(super) struct Textures {
    visible: HashMap<u64, Texture>,
    recent: Vec<Texture>,
}

impl Textures {
    pub(super) fn visible<'a>(
        &mut self,
        pictures: impl IntoIterator<Item = &'a Picture>,
        mut release: impl FnMut(Arc<RenderImage>),
    ) {
        let mut previous = std::mem::take(&mut self.visible);
        for (_, texture) in previous.extract_if(|_, t| t.source.strong_count() > 0) {
            self.recent.push(texture);
        }
        for picture in pictures {
            self.visible.entry(picture.id).or_insert_with(|| {
                previous
                    .remove(&picture.id)
                    .unwrap_or_else(|| Texture::load(picture, &mut self.recent))
            });
        }
        for texture in previous.into_values() {
            release(texture.image);
        }
        for expired in self.recent.extract_if(.., |t| t.source.strong_count() == 0) {
            release(expired.image);
        }
        while self.recent.len() > MAX_RECENT
            || self
                .recent
                .iter()
                .map(|t| t.image.as_bytes(0).unwrap().len())
                .sum::<usize>()
                > MAX_RECENT_BYTES
        {
            release(self.recent.remove(0).image);
        }
    }

    pub(super) fn get(&self, id: u64) -> Arc<RenderImage> {
        self.visible[&id].image.clone()
    }
}

impl Texture {
    fn load(picture: &Picture, recent: &mut Vec<Self>) -> Self {
        let source = if picture.still && picture.pixels.len() <= MAX_RECENT_BYTES {
            let key = Arc::downgrade(&picture.pixels);
            if let Some(i) = recent.iter().position(|t| t.source.ptr_eq(&key)) {
                return recent.remove(i);
            }
            key
        } else {
            Weak::new()
        };
        let (width, height) = picture.pixels.dimensions();
        let (pixels, _) = picture.pixels.as_raw().as_chunks::<4>();
        let bgra = pixels
            .iter()
            .map(|&[r, g, b, a]| [b, g, r, a])
            .collect::<Vec<_>>()
            .into_flattened();
        let bgra = RgbaImage::from_raw(width, height, bgra).unwrap();
        Self {
            source,
            image: Arc::new(RenderImage::new([image::Frame::new(bgra)])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn still(id: u64) -> Picture {
        Picture {
            id,
            pixels: Arc::new(RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 4]))),
            still: true,
        }
    }

    #[test]
    fn redisplaying_cached_pixels_reuses_the_bgra_image_until_decode_eviction() {
        let mut textures = Textures::default();
        let first = still(1);
        let second = still(2);
        let mut released = Vec::new();
        let mut release = |image: Arc<RenderImage>| released.push(image.id);
        textures.visible([&first], &mut release);
        let image = textures.get(1);
        assert_eq!(image.as_bytes(0).unwrap(), [3, 2, 1, 4]);
        textures.visible([], &mut release);
        textures.visible([&second], &mut release);
        let other = textures.get(2);
        assert_ne!(other.id, image.id);
        let revisit = Picture { id: 3, ..first };
        textures.visible([&revisit], &mut release);
        assert_eq!(textures.get(3).id, image.id);
        drop(second);
        textures.visible([&revisit], &mut release);
        assert_eq!(released, [other.id]);
    }

    #[test]
    fn conversion_preserves_alpha_and_the_shared_rgba_source() {
        let mut textures = Textures::default();
        let rgba = [5, 10, 15, 0, 20, 25, 30, 128, 35, 40, 45, 255];
        let picture = Picture {
            id: 1,
            pixels: Arc::new(RgbaImage::from_raw(3, 1, rgba.to_vec()).unwrap()),
            still: true,
        };
        textures.visible([&picture], |_| {});
        assert_eq!(
            textures.get(1).as_bytes(0).unwrap(),
            [15, 10, 5, 0, 30, 25, 20, 128, 45, 40, 35, 255]
        );
        assert_eq!(picture.pixels.as_raw().as_slice(), rgba);
    }

    #[test]
    fn transient_frames_are_released_as_soon_as_they_leave_the_view() {
        let mut textures = Textures::default();
        let frame = Picture {
            still: false,
            ..still(1)
        };
        let mut released = Vec::new();
        let mut release = |image: Arc<RenderImage>| released.push(image.id);
        textures.visible([&frame], &mut release);
        let image = textures.get(1);
        textures.visible([&frame], &mut release);
        assert_eq!(textures.get(1).id, image.id);
        textures.visible([], &mut release);
        assert_eq!(released, [image.id]);
    }

    #[test]
    fn recent_previews_evict_the_least_recently_displayed_image() {
        let mut textures = Textures::default();
        let pictures = (0..=MAX_RECENT as u64).map(still).collect::<Vec<_>>();
        let mut released = Vec::new();
        let mut release = |image: Arc<RenderImage>| released.push(image.id);
        textures.visible([&pictures[0]], &mut release);
        textures.visible([&pictures[1]], &mut release);
        let oldest = textures.get(1);
        for picture in &pictures[2..MAX_RECENT] {
            textures.visible([picture], &mut release);
        }
        textures.visible([&pictures[0]], &mut release);
        let first = textures.get(0);
        textures.visible([&pictures[MAX_RECENT]], &mut release);
        textures.visible([], &mut release);
        textures.visible([&pictures[0]], &mut release);
        assert_eq!(textures.get(0).id, first.id);
        assert_eq!(released, [oldest.id]);
    }
}
