use std::io::{self, BufRead, Read, Seek, SeekFrom};

use image::RgbaImage;
use zune_jpeg::{
    JpegDecoder, JpegScale,
    zune_core::{bytestream::ZSeekFrom, colorspace::ColorSpace, options::DecoderOptions},
};

use super::{
    CORRUPT, Input, MAX_BYTES, PreviewTarget, RowWindow, TOO_LARGE, Thumbnail, read_error,
};

mod spectral;
pub(super) use spectral::ScanIndex;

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

pub(super) fn coefficient_bytes(decoder: &mut Decoder) -> Option<u64> {
    if !decoder.buffers_all_coefficients()? {
        return Some(0);
    }
    let (w, h) = decoder.dimensions()?;
    let planes = decoder.raw_output().layout()?;
    let mut across = 0;
    let mut down = 0;
    let mut blocks = 0;
    for plane in planes {
        let x = plane.horizontal_sampling_factor;
        let y = plane.vertical_sampling_factor;
        across = across.max(x);
        down = down.max(y);
        blocks += x * y;
    }
    if across == 0 || down == 0 {
        return None;
    }
    let mcus = w.div_ceil(8 * across) as u64 * h.div_ceil(8 * down) as u64;
    // 每块保留 64 个系数，渐进扫描还需一份非零掩码。
    let block_bytes = size_of::<[i16; 64]>() + size_of::<u64>();
    Some(mcus * blocks as u64 * block_bytes as u64)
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

pub(super) fn row_thumbnail(
    decoder: &mut Decoder,
    size: (u32, u32),
    target: (u32, u32),
    window: RowWindow,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Thumbnail> {
    if !supports_overview(size)
        || target.0 == 0
        || target.1 == 0
        || window == RowWindow::FULL && decoder.buffers_all_coefficients() != Some(true)
        || cancelled()
    {
        return None;
    }
    let ratio = scale(decoder, size, target).0?;
    let side = ratio.numerator() * 8 / ratio.denominator();
    let (w, h) = decoder.scaled_dimensions(ratio)?;
    let scaled = (w as u32, h as u32);
    if side > 4 || w * h > 6 * 1024 * 1024 || super::intermediate_size(scaled, target).is_some() {
        return None;
    }
    let bounds = (target.0.min(scaled.0), target.1.min(scaled.1));
    let output = super::rows::scaled_size(scaled, bounds);
    row_image(
        decoder,
        side,
        scaled,
        output,
        window.rows(output.1),
        cancelled,
    )
}

pub(super) fn supports_overview((width, height): (u32, u32)) -> bool {
    width <= 2048 && height >= 8192
}

pub(super) fn preview(
    decoder: &mut Decoder,
    size: (u32, u32),
    target: PreviewTarget,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<RgbaImage> {
    let (w, h) = size;
    if !supports_overview(size) {
        return None;
    }
    let (side, output) = match target {
        PreviewTarget::Fit | PreviewTarget::OverviewOnly => (1, (w.div_ceil(8), h.div_ceil(8))),
        PreviewTarget::Limit(limit)
            if limit < w.max(h) || decoder.buffers_all_coefficients() != Some(true) =>
        {
            return None;
        }
        PreviewTarget::Limit(_) | PreviewTarget::Rows { .. } => (8, size),
    };
    let rows = match target {
        PreviewTarget::Rows { band, .. } => {
            if band.full != h || band.first >= band.end || band.end > h {
                return None;
            }
            band.first..band.end
        }
        _ => 0..output.1,
    };
    // 整图可能超过内存上限，底图和局部放大只分配实际输出行。
    if u64::from(output.0) * u64::from(rows.end - rows.start) > MAX_BYTES / 4 {
        return None;
    }
    row_image(decoder, side, output, output, rows, cancelled).map(|image| image.pixels)
}

fn row_image(
    decoder: &mut Decoder,
    side: usize,
    size: (u32, u32),
    target: (u32, u32),
    rows: std::ops::Range<u32>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Thumbnail> {
    // 各次扫描共享同一份压缩数据。回退整图解码时仍须从原来的扫描位置继续。
    let reader = decoder.inner_reader();
    let pos = reader.position().ok()?;
    let data = (|| {
        let bytes = reader.seek(ZSeekFrom::End(0)).ok()?;
        if bytes > 16 << 20 {
            return None;
        }
        reader.set_position(0).ok()?;
        // 临时压缩数据由各次扫描共享，解码结束时整段归还，避免工作线程的堆长期保留大块内存。
        let mut data = memmap2::MmapMut::map_anon(bytes as usize).ok()?;
        for chunk in data.chunks_mut(64 * 1024) {
            reader.read_exact(chunk).ok()?;
        }
        Some(data)
    })();
    reader.seek(ZSeekFrom::Start(pos)).ok()?;
    let data = data?;
    if cancelled() {
        return None;
    }
    spectral::decode(decoder, &data, side, size, target, rows, cancelled)
}

#[cfg(test)]
pub(super) mod tests;
