use image::RgbaImage;
use std::ops::Range;

// 用固定的相对边界合并小幅滚动。实际输出高度要到 JPEG 采样比例确定后才知道。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct RowWindow {
    start: u32,
    end: u32,
}

impl RowWindow {
    const PARTS: u32 = 16;
    const MARGIN: u32 = 2;
    pub const FULL: Self = Self {
        start: 0,
        end: Self::PARTS,
    };

    pub fn around(visible: &Range<f32>) -> Self {
        if !(0.0 <= visible.start && visible.start < visible.end && visible.end <= 1.0)
            || visible.end - visible.start >= 0.25
        {
            return Self::FULL;
        }
        let scale = Self::PARTS as f32;
        Self {
            start: ((visible.start * scale) as u32).saturating_sub(Self::MARGIN),
            end: ((visible.end * scale).ceil() as u32 + Self::MARGIN).min(Self::PARTS),
        }
    }

    pub fn rows(self, height: u32) -> Range<u32> {
        let scale = |n| u64::from(height) * u64::from(n);
        let parts = u64::from(Self::PARTS);
        (scale(self.start) / parts) as u32..scale(self.end).div_ceil(parts) as u32
    }

    pub fn key(self) -> [u8; 2] {
        [self.start as u8, self.end as u8]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub first: u32,
    pub end: u32,
    pub full: u32,
}

impl Band {
    pub(crate) fn covers(self, visible: &Range<f32>) -> bool {
        let needed = RowWindow::around(visible).rows(self.full);
        self.first <= needed.start && self.end >= needed.end
    }
}

pub(crate) struct Thumbnail {
    pub pixels: RgbaImage,
    pub band: Option<Band>,
}

impl Thumbnail {
    pub fn complete(pixels: RgbaImage) -> Self {
        Self { pixels, band: None }
    }
    pub fn from_rows(pixels: RgbaImage, first: u32, full: u32) -> Self {
        let band = (pixels.height() != full).then_some(Band {
            first,
            end: first + pixels.height(),
            full,
        });
        Self { pixels, band }
    }
}

// image::imageops::thumbnail 先用 f32 求起点，再加步长求终点。
// 两端分别向上取整，相邻区间可能共用或跳过一个像素。
fn spans(source: u32, output: u32) -> impl Iterator<Item = Range<usize>> {
    let step = source as f32 / output as f32;
    (0..output).map(move |index| {
        let start = index as f32 * step;
        let first = (start.ceil() as u32).min(source - 1);
        let end = ((start + step).ceil() as u32).min(source);
        first as usize..end as usize
    })
}

pub(super) fn bounds(
    (width, height): (u32, u32),
    target: (u32, u32),
    source_bytes: usize,
) -> Option<(u32, u32)> {
    let target = super::intermediate_size((width, height), target).unwrap_or(target);
    let input = u64::from(width) * 4;
    let scratch =
        u64::from(width.min(target.0)) * (size_of::<[u64; 4]>() + size_of::<Range<usize>>()) as u64;
    // f32 只能逐个表示不超过 2²⁴ 的整像素坐标。
    (width.max(height) <= (1 << 24)
        && source_bytes as u64 + input + scratch < input * u64::from(height))
    .then_some(target)
}

pub(super) fn thumbnail(
    (width, height): (u32, u32),
    target: (u32, u32),
    mut read: impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<RgbaImage, String> {
    let output = scaled_size((width, height), target);
    let mut next = 0;
    let image = band((width, height), output, 0..output.1, |_, row| {
        next += 1;
        read(row)
    })?;
    if next < height {
        let mut tail = vec![0; width as usize * 4];
        for _ in next..height {
            read(&mut tail)?;
        }
    }
    Ok(image)
}

pub(super) fn scaled_size((width, height): (u32, u32), target: (u32, u32)) -> (u32, u32) {
    let scale = (target.0 as f64 / width as f64).min(target.1 as f64 / height as f64);
    let scaled = |n: u32| ((n as f64 * scale).round() as u32).max(1);
    (scaled(width), scaled(height))
}

pub(super) fn band(
    (width, height): (u32, u32),
    (w, h): (u32, u32),
    range: Range<u32>,
    mut read: impl FnMut(usize, &mut [u8]) -> Result<(), String>,
) -> Result<RgbaImage, String> {
    let mut output = RgbaImage::new(w, range.end - range.start);
    if (width, height) == (w, h) {
        for (y, row) in range.zip(output.chunks_exact_mut(width as usize * 4)) {
            read(y as usize, row)?;
        }
        return Ok(output);
    }
    let columns: Vec<_> = spans(width, w).collect();
    let mut sums = vec![[0u64; 4]; w as usize];
    let mut row = vec![0; width as usize * 4];
    let mut next = None;
    for (rows, out) in spans(height, h)
        .skip(range.start as usize)
        .zip(output.rows_mut())
    {
        sums.fill([0; 4]);
        for y in rows.clone() {
            let index = next.get_or_insert(y);
            while *index <= y {
                read(*index, &mut row)?;
                *index += 1;
            }
            let pixels = row.as_chunks::<4>().0;
            for (sum, span) in sums.iter_mut().zip(&columns) {
                for pixel in &pixels[span.clone()] {
                    for c in 0..4 {
                        sum[c] += u64::from(pixel[c]);
                    }
                }
            }
        }
        for ((pixel, sum), span) in out.zip(&sums).zip(&columns) {
            let count = (span.len() * rows.len()) as u64;
            pixel.0 = sum.map(|channel| ((channel + count / 2) / count) as u8);
        }
    }
    Ok(output)
}
