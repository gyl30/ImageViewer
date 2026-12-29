use std::{fs::File, io::BufReader};

use image::RgbaImage;
use png::{BitDepth, ColorType};

use super::{CORRUPT, MAX_BYTES, TOO_LARGE, expand_rgb8_in_place, read_error, rows};

pub(super) type Decoder = png::Reader<BufReader<File>>;

pub(super) fn open(input: BufReader<File>) -> Result<Decoder, String> {
    let mut decoder = png::Decoder::new_with_limits(
        input,
        png::Limits {
            bytes: MAX_BYTES as usize,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND);
    decoder.set_ignore_text_chunk(false);
    decoder.read_info().map_err(read_error)
}

pub(super) fn decode(
    mut decoder: Decoder,
    target: Option<(u32, u32)>,
) -> Result<RgbaImage, String> {
    let info = decoder.info();
    let (w, h) = info.size();
    let bytes = decoder
        .output_buffer_size()
        .filter(|&n| n <= MAX_BYTES as usize)
        .ok_or(TOO_LARGE)?;
    let (color, depth) = decoder.output_color_type();
    let sequential =
        !info.interlaced && info.animation_control.is_none() && info.frame_control.is_none();
    if sequential
        && let Some(target) = target
        && let Some(bounds) = rows::bounds((w, h), target, bytes / h as usize)
    {
        let output = rows::thumbnail((w, h), bounds, |row| {
            let source = decoder.next_row().map_err(read_error)?.ok_or(CORRUPT)?;
            convert(source.data(), row, color, depth);
            Ok(())
        })?;
        finish(&mut decoder)?;
        return Ok(super::fit(image::DynamicImage::ImageRgba8(output), target).into_rgba8());
    }

    if depth == BitDepth::Eight && matches!(color, ColorType::Rgb | ColorType::Rgba) {
        let mut output = RgbaImage::new(w, h);
        decoder.next_frame(&mut output).map_err(read_error)?;
        if color == ColorType::Rgb {
            expand_rgb8_in_place(&mut output);
        }
        return Ok(output);
    }

    if sequential && h > 1 {
        let mut output = RgbaImage::new(w, h);
        for row in output.chunks_exact_mut(w as usize * 4) {
            let source = decoder.next_row().map_err(read_error)?.ok_or(CORRUPT)?;
            convert(source.data(), row, color, depth);
        }
        finish(&mut decoder)?;
        return Ok(output);
    }

    let mut data = vec![0; bytes];
    decoder.next_frame(&mut data).map_err(read_error)?;
    drop(decoder);
    let mut output = RgbaImage::new(w, h);
    convert(&data, &mut output, color, depth);
    Ok(output)
}

// png 的最后一个 Some(row) 尚未校验本帧剩余的压缩数据。
fn finish(decoder: &mut Decoder) -> Result<(), String> {
    match decoder.next_row().map_err(read_error)? {
        None => Ok(()),
        Some(_) => Err(CORRUPT.into()),
    }
}

fn convert(source: &[u8], row: &mut [u8], color: ColorType, depth: BitDepth) {
    if depth == BitDepth::Eight && color == ColorType::Rgba {
        row.copy_from_slice(source);
        return;
    }
    let channels = color.samples();
    let size = channels * if depth == BitDepth::Sixteen { 2 } else { 1 };
    for (pixel, dest) in source.chunks_exact(size).zip(row.as_chunks_mut::<4>().0) {
        let value = |i: usize| {
            if depth == BitDepth::Eight {
                pixel[i]
            } else {
                let n = u16::from_be_bytes([pixel[i * 2], pixel[i * 2 + 1]]);
                ((u32::from(n) + 128) / 257) as u8
            }
        };
        *dest = match color {
            ColorType::Grayscale => [value(0), value(0), value(0), 255],
            ColorType::GrayscaleAlpha => [value(0), value(0), value(0), value(1)],
            ColorType::Rgb => [value(0), value(1), value(2), 255],
            ColorType::Rgba => [value(0), value(1), value(2), value(3)],
            ColorType::Indexed => unreachable!("EXPAND 已展开调色板"),
        };
    }
}
