use std::{fs::File, io::BufReader};

use image::RgbaImage;
use zune_jpeg::{
    JpegDecoder, JpegScale,
    zune_core::{colorspace::ColorSpace, options::DecoderOptions},
};

use super::{CORRUPT, MAX_BYTES, TOO_LARGE, read_error};

pub(super) type Decoder = JpegDecoder<BufReader<File>>;

pub(super) fn open(file: BufReader<File>) -> Result<Decoder, String> {
    let options = DecoderOptions::default()
        .set_max_width(u16::MAX.into())
        .set_max_height(u16::MAX.into())
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(file, options);
    decoder.decode_headers().map_err(read_error)?;
    Ok(decoder)
}

fn choose_scale(
    decoder: &mut Decoder,
    (width, height): (u32, u32),
    target: (u32, u32),
) -> Result<(), String> {
    use JpegScale::*;
    let desired = (target.0 as f64 / width as f64).min(target.1 as f64 / height as f64);
    for ratio in [
        SevenEighths,
        ThreeQuarters,
        FiveEighths,
        Half,
        ThreeEighths,
        Quarter,
        Eighth,
    ] {
        let (w, h) = decoder.output_dimensions().ok_or(CORRUPT)?;
        if w * h <= MAX_BYTES as usize / 4
            && desired > ratio.numerator() as f64 / ratio.denominator() as f64
        {
            break;
        }
        if decoder.scaled_dimensions(ratio).is_none() {
            break;
        }
        decoder.set_options(decoder.options().jpeg_set_scale(ratio));
    }
    Ok(())
}

pub(super) fn decode(
    decoder: &mut Decoder,
    size: (u32, u32),
    target: (u32, u32),
) -> Result<RgbaImage, String> {
    // 渐进式和部分多扫描 JPEG 需要缓存整图系数，缩小输出不能省掉这部分内存。
    if u64::from(size.0) * u64::from(size.1) > 1024 * 1024 * 1024 / 4
        && decoder.buffers_all_coefficients() != Some(false)
    {
        return Err(TOO_LARGE.into());
    }
    choose_scale(decoder, size, target)?;
    let (w, h) = decoder.output_dimensions().ok_or(CORRUPT)?;
    if w * h > MAX_BYTES as usize / 4 {
        return Err(TOO_LARGE.into());
    }
    let data = decoder.decode().map_err(read_error)?;
    RgbaImage::from_raw(w as u32, h as u32, data).ok_or_else(|| CORRUPT.into())
}
