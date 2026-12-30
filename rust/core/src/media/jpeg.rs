use std::io::{self, BufRead, Read, Seek, SeekFrom};

use image::RgbaImage;
use zune_jpeg::{
    JpegDecoder, JpegScale,
    zune_core::{colorspace::ColorSpace, options::DecoderOptions},
};

use super::{CORRUPT, Input, MAX_BYTES, TOO_LARGE, read_error};

pub(super) type Decoder = JpegDecoder<Reader>;

// zune-jpeg 频繁回退几字节。BufReader::seek 会丢弃已读缓冲区，seek_relative 可以复用它。
pub(super) struct Reader {
    input: Input,
    position: u64,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buf)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl BufRead for Reader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.input.fill_buf()
    }

    fn consume(&mut self, count: usize) {
        self.input.consume(count);
        self.position += count as u64;
    }
}

impl Seek for Reader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        if let SeekFrom::Current(delta) = from
            && let Some(next) = self.position.checked_add_signed(delta)
        {
            self.input.seek_relative(delta)?;
            self.position = next;
        } else {
            self.position = self.input.seek(from)?;
        }
        Ok(self.position)
    }
}

pub(super) fn open(mut input: Input) -> Result<Decoder, String> {
    let file = Reader {
        position: input.stream_position().map_err(read_error)?,
        input,
    };
    let options = DecoderOptions::default()
        .set_max_width(u16::MAX.into())
        .set_max_height(u16::MAX.into())
        .jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(file, options);
    decoder.decode_headers().map_err(read_error)?;
    Ok(decoder)
}

pub(super) fn scale(
    decoder: &Decoder,
    (width, height): (u32, u32),
    target: (u32, u32),
) -> (Option<JpegScale>, u64) {
    use JpegScale::*;
    let mut scale = None;
    let mut pixels = u64::from(width) * u64::from(height);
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
        if pixels <= MAX_BYTES / 4
            && desired > ratio.numerator() as f64 / ratio.denominator() as f64
        {
            break;
        }
        let Some((w, h)) = decoder.scaled_dimensions(ratio) else {
            break;
        };
        scale = Some(ratio);
        pixels = w as u64 * h as u64;
    }
    (scale, pixels)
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
    if let (Some(ratio), _) = scale(decoder, size, target) {
        decoder.set_options(decoder.options().jpeg_set_scale(ratio));
    }
    let (w, h) = decoder.output_dimensions().ok_or(CORRUPT)?;
    if w * h > MAX_BYTES as usize / 4 {
        return Err(TOO_LARGE.into());
    }
    let data = decoder.decode().map_err(read_error)?;
    RgbaImage::from_raw(w as u32, h as u32, data).ok_or_else(|| CORRUPT.into())
}
