use super::*;
use image::{GenericImage, GenericImageView, RgbaImage, imageops};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Region {
    pub fn visible(
        image: &RgbaImage,
        rect: Rect,
        viewport: Rect,
        uv: [Pos2; 4],
        texture_limit: u32,
    ) -> (Self, Rect) {
        Self::for_size(image.dimensions(), rect, viewport, uv, texture_limit)
    }

    pub(crate) fn for_size(
        (w, h): (u32, u32),
        rect: Rect,
        viewport: Rect,
        uv: [Pos2; 4],
        texture_limit: u32,
    ) -> (Self, Rect) {
        let [origin, right, _, bottom] = uv;
        let dx = right - origin;
        let dy = bottom - origin;
        let dimensions = vec2(w as f32, h as f32);
        let pixel = |point: Pos2| {
            let t = (point - rect.min) / rect.size();
            ((origin + dx * t.x + dy * t.y).to_vec2() * dimensions).to_pos2()
        };
        let visible = rect.intersect(viewport);
        let crop = Rect::from_two_pos(pixel(visible.min), pixel(visible.max));
        const GRID: u32 = 128;
        let extent = |a: f32, b: f32, limit: u32, span: f32| {
            let first = (a.floor() as u32).min(limit - 1);
            let end = (b.ceil() as u32).clamp(first + 1, limit);
            let start = first - first % GRID;
            let stop = end
                .checked_next_multiple_of(GRID)
                .unwrap_or(limit)
                .min(limit);
            // 放大后网格外扩的像素也可能超出软件渲染器的坐标范围。
            let displayed = (stop - start) as f32 * span / limit as f32;
            if stop - start <= texture_limit && displayed <= texture_limit as f32 {
                (start, stop - start)
            } else {
                (first, end - first)
            }
        };
        let span = (dx * rect.width() + dy * rect.height()).abs();
        let (x, width) = extent(crop.min.x, crop.max.x, w, span.x);
        let (y, height) = extent(crop.min.y, crop.max.y, h, span.y);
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

    pub(crate) fn full_rows(self, image: &RgbaImage, limit: u32) -> bool {
        self.x == 0 && self.width == image.width() && self.width.max(self.height) <= limit
    }

    pub(crate) fn rows(self) -> std::ops::Range<u32> {
        self.y..self.y + self.height
    }

    pub(crate) fn relative_to(self, first: u32) -> Self {
        Self {
            y: self.y - first,
            ..self
        }
    }

    pub fn pixels(self, image: &RgbaImage, limit: u32) -> RgbaImage {
        let crop = imageops::crop_imm(image, self.x, self.y, self.width, self.height);
        let longest = self.width.max(self.height);
        if longest <= limit {
            let mut pixels = RgbaImage::new(crop.width(), crop.height());
            pixels
                .copy_from(&*crop, 0, 0)
                .expect("裁剪区域与目标尺寸相同");
            return pixels;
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
        let source = RgbaImage::from_fn(512, 384, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let mut rotated = source.clone();
        let mut view = View::default();
        let mut mode = Mode::Actual;
        for turns in 0..4 {
            let size = view.size(vec2(512., 384.));
            let rect = Rect::from_min_size(pos2(-173., -149.), size);
            let viewport = Rect::from_min_size(Pos2::ZERO, vec2(100., 81.));
            for mirror in [false, true] {
                let mut expected = rotated.clone();
                if mirror {
                    imageops::flip_horizontal_in_place(&mut expected);
                }
                for limit in [100, 256] {
                    let (region, dest) = Region::visible(&source, rect, viewport, view.uv(), limit);
                    assert!(dest.contains_rect(viewport));
                    assert!(dest.size().max_elem() <= limit as f32);
                    let mut actual = region.pixels(&source, limit);
                    for _ in 0..turns {
                        actual = imageops::rotate90(&actual);
                    }
                    if mirror {
                        imageops::flip_horizontal_in_place(&mut actual);
                    }
                    let offset = viewport.min - dest.min;
                    assert_eq!(
                        imageops::crop_imm(&actual, offset.x as u32, offset.y as u32, 100, 81)
                            .to_image(),
                        imageops::crop_imm(&expected, 173, 149, 100, 81).to_image()
                    );
                }
                view.change(Change::Horizontal, &mut mode, 1., Vec2::ZERO);
            }
            view.change(Change::Right, &mut mode, 1., Vec2::ZERO);
            rotated = imageops::rotate90(&rotated);
        }
    }
}
