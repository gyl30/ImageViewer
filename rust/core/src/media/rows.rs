use image::RgbaImage;
use std::ops::Range;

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
    let scale = (target.0 as f64 / width as f64).min(target.1 as f64 / height as f64);
    let scaled = |n: u32| ((n as f64 * scale).round() as u32).max(1);
    let (w, h) = (scaled(width), scaled(height));
    let mut output = RgbaImage::new(w, h);
    if (width, height) == (w, h) {
        for row in output.chunks_exact_mut(width as usize * 4) {
            read(row)?;
        }
        return Ok(output);
    }
    let columns: Vec<_> = spans(width, w).collect();
    let mut sums = vec![[0u64; 4]; w as usize];
    let mut row = vec![0; width as usize * 4];
    let mut next = 0;
    for (rows, out) in spans(height, h).zip(output.rows_mut()) {
        sums.fill([0; 4]);
        for y in rows.clone() {
            while next <= y {
                read(&mut row)?;
                next += 1;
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
    for _ in next..height as usize {
        read(&mut row)?;
    }
    Ok(output)
}
