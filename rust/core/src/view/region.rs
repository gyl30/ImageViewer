use super::*;
use image::{RgbaImage, imageops};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Region {
    pub fn visible(image: &RgbaImage, rect: Rect, viewport: Rect, uv: [Pos2; 4]) -> (Self, Rect) {
        let [origin, right, _, bottom] = uv;
        let dx = right - origin;
        let dy = bottom - origin;
        let dimensions = vec2(image.width() as f32, image.height() as f32);
        let pixel = |point: Pos2| {
            let t = (point - rect.min) / rect.size();
            ((origin + dx * t.x + dy * t.y).to_vec2() * dimensions).to_pos2()
        };
        let visible = rect.intersect(viewport);
        let crop = Rect::from_two_pos(pixel(visible.min), pixel(visible.max));
        let extent = |a: f32, b: f32, limit: u32| {
            let first = (a.floor() as u32).min(limit - 1);
            let end = (b.ceil() as u32).clamp(first + 1, limit);
            (first, end - first)
        };
        let (x, width) = extent(crop.min.x, crop.max.x, image.width());
        let (y, height) = extent(crop.min.y, crop.max.y, image.height());
        let screen = |x: u32, y: u32| {
            let p = vec2(x as f32, y as f32) / dimensions - origin.to_vec2();
            rect.min + vec2(p.dot(dx), p.dot(dy)) * rect.size()
        };
        let destination = Rect::from_two_pos(screen(x, y), screen(x + width, y + height));
        (
            Self {
                x,
                y,
                width,
                height,
            },
            destination,
        )
    }

    pub fn pixels(self, image: &RgbaImage, limit: u32) -> RgbaImage {
        let crop = imageops::crop_imm(image, self.x, self.y, self.width, self.height);
        let longest = self.width.max(self.height);
        if longest <= limit {
            return crop.to_image();
        }
        let scaled = |n: u32| (u64::from(n) * u64::from(limit) / u64::from(longest)).max(1) as u32;
        imageops::thumbnail(&*crop, scaled(self.width), scaled(self.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_matches_rotating_and_mirroring_the_full_image_first() {
        let source = RgbaImage::from_fn(8, 4, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let mut rotated = source.clone();
        let mut view = View::default();
        let mut mode = Mode::Actual;
        for turns in 0..4 {
            let size = view.size(vec2(8., 4.));
            let rect = Rect::from_min_size(pos2(-1., 0.), size);
            let viewport = Rect::from_min_size(Pos2::ZERO, vec2(2., 3.));
            for mirror in [false, true] {
                let (region, dest) = Region::visible(&source, rect, viewport, view.uv());
                assert_eq!(dest, viewport);
                let mut actual = region.pixels(&source, 8);
                for _ in 0..turns {
                    actual = imageops::rotate90(&actual);
                }
                let mut expected = rotated.clone();
                if mirror {
                    imageops::flip_horizontal_in_place(&mut actual);
                    imageops::flip_horizontal_in_place(&mut expected);
                }
                assert_eq!(actual, imageops::crop_imm(&expected, 1, 0, 2, 3).to_image());
                view.change(Change::Horizontal, &mut mode, 1., Vec2::ZERO);
            }
            view.change(Change::Right, &mut mode, 1., Vec2::ZERO);
            rotated = imageops::rotate90(&rotated);
        }
    }
}
