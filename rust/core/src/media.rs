use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek},
    path::Path,
    time::{Duration, SystemTime},
};

use image::{
    AnimationDecoder, DynamicImage, Frames, ImageDecoder, ImageFormat, ImageReader, Limits,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
    metadata::{LoopCount, Orientation},
};

pub use image::RgbaImage;
use input::Input;

mod extra;
mod input;
mod jpeg;
mod pdf;
mod png_reader;
mod previews;
mod rows;
pub use previews::{PreviewDecoder, PreviewStream, SharedFrame};
pub use rows::Band;
pub(crate) use rows::{RowWindow, Thumbnail};
mod status;
mod svg;
mod xbitmap;

#[cfg(test)]
mod tests;

pub const FILE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "bmp", "gif", "webp", "tif", "tiff", "ico", "cur", "tga", "pbm",
    "pgm", "ppm", "pnm", "pam", "svg", "svgz", "xbm", "xpm", "wbmp", "icns", "pdf",
];

pub(crate) const TEXTURE_LIMIT: u32 = 8192;
const DOCUMENT_LIMIT: u64 = 16 * 1024 * 1024;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const TOO_LARGE: &str = "图片过大，无法安全解码";
const CORRUPT: &str = "文件格式不受支持或文件已损坏";
const CHANGED: &str = "文件已更改，请重新打开";

#[derive(Clone)]
pub struct Frame<P = RgbaImage> {
    pub pixels: P,
    pub delay: Option<Duration>,
    pub status: String,
    pub(crate) extent: FrameExtent,
}

#[derive(Clone, Copy)]
pub(crate) enum FrameExtent {
    Full,
    Overview {
        size: (u32, u32),
        row_version: Option<FileVersion>,
    },
    Rows(Band),
}

enum Decoder {
    Pixels(RgbaImage),
    Still(Box<dyn ImageDecoder>),
    Jpeg(Box<jpeg::Decoder>),
    Png(Box<png_reader::Decoder>),
    Animation(Frames<'static>, LoopCount),
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Raster(ImageFormat),
    Named(&'static str),
}

struct Source {
    format: Format,
    size: (u32, u32),
    orientation: Orientation,
    exif: Option<exif::Exif>,
    decoder: Decoder,
}

fn read_error(e: impl std::fmt::Display) -> String {
    format!("无法读取图片数据：{e}")
}

fn read_document(input: impl Read) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    input
        .take(DOCUMENT_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(read_error)?;
    if data.len() as u64 > DOCUMENT_LIMIT {
        return Err(TOO_LARGE.into());
    }
    Ok(data)
}

fn webp_exif(file: &mut Input) -> std::io::Result<Option<exif::Exif>> {
    let header = file.fill_buf()?;
    if header.get(12..16) != Some(b"VP8X") || header.get(20).is_none_or(|b| b & 8 == 0) {
        return Ok(None);
    }
    // image 的 WebP 适配器没有暴露元数据分配上限。
    let data = image_webp::WebPDecoder::new(&mut *file)
        .ok()
        .and_then(|mut reader| {
            reader.set_memory_limit(8 * 1024 * 1024);
            reader.exif_metadata().ok().flatten()
        });
    file.rewind()?;
    Ok(data.and_then(|mut bytes| {
        if bytes.starts_with(b"Exif\0\0") {
            bytes.drain(..6);
        }
        exif::Reader::new().read_raw(bytes).ok()
    }))
}

impl Source {
    fn open(
        path: &Path,
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::from_input(path, input::open(path, cancelled).map_err(read_error)?)
    }

    fn from_input(path: &Path, mut input: Input) -> Result<Self, String> {
        let header = input.fill_buf().map_err(read_error)?;
        let format = match image::guess_format(header) {
            Ok(format) => format,
            Err(_) => {
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                if matches!(header, [0, 0, 2, 0, lo, hi, ..] if *lo != 0 || *hi != 0) {
                    ImageFormat::Ico
                } else if ext.eq_ignore_ascii_case("tga")
                    || extra::has_tga_footer(&mut input).map_err(read_error)?
                {
                    ImageFormat::Tga
                } else {
                    return extra::open(&ext.to_ascii_lowercase(), input);
                }
            }
        };
        let label = match format {
            ImageFormat::Pnm => Format::Named(match input.fill_buf().map_err(read_error)?.get(1) {
                Some(b'1' | b'4') => "PBM",
                Some(b'2' | b'5') => "PGM",
                Some(b'3' | b'6') => "PPM",
                _ => "PAM",
            }),
            _ => Format::Raster(format),
        };
        let mut reader = ImageReader::with_format(input, format);
        let mut limits = Limits::default();
        limits.max_alloc = Some(MAX_BYTES);
        let (size, exif, mut decoder) = match format {
            ImageFormat::Jpeg => {
                let decoder = jpeg::open(reader.into_inner())?;
                let (w, h) = decoder.dimensions().ok_or(CORRUPT)?;
                let exif = decoder
                    .exif()
                    .and_then(|data| exif::Reader::new().read_raw(data.clone()).ok());
                ((w as u32, h as u32), exif, Decoder::Jpeg(Box::new(decoder)))
            }
            ImageFormat::Png => {
                let decoder = png_reader::open(reader.into_inner())?;
                let info = decoder.info();
                let exif = info
                    .exif_metadata
                    .as_ref()
                    .and_then(|data| exif::Reader::new().read_raw(data.to_vec()).ok());
                (info.size(), exif, Decoder::Png(Box::new(decoder)))
            }
            ImageFormat::Gif => {
                let mut decoder = GifDecoder::new(reader.into_inner()).map_err(read_error)?;
                decoder.set_limits(limits).map_err(read_error)?;
                let loops = decoder.loop_count();
                (
                    decoder.dimensions(),
                    None,
                    Decoder::Animation(decoder.into_frames(), loops),
                )
            }
            ImageFormat::WebP => {
                let mut file = reader.into_inner();
                let exif = webp_exif(&mut file).map_err(read_error)?;
                let decoder = WebPDecoder::new(file).map_err(read_error)?;
                let size = decoder.dimensions();
                let decoder = if decoder.has_animation() {
                    let loops = decoder.loop_count();
                    Decoder::Animation(decoder.into_frames(), loops)
                } else {
                    Decoder::Still(Box::new(decoder))
                };
                (size, exif, decoder)
            }
            ImageFormat::Ico => {
                let decoder = extra::icon(reader.into_inner(), limits)?;
                (decoder.dimensions(), None, Decoder::Still(decoder))
            }
            ImageFormat::Bmp | ImageFormat::Pnm | ImageFormat::Tga | ImageFormat::Tiff => {
                reader.limits(limits);
                let mut decoder = reader.into_decoder().map_err(read_error)?;
                let exif = decoder
                    .exif_metadata()
                    .ok()
                    .flatten()
                    .and_then(|data| exif::Reader::new().read_raw(data).ok());
                (
                    decoder.dimensions(),
                    exif,
                    Decoder::Still(Box::new(decoder)),
                )
            }
            _ => return Err(CORRUPT.into()),
        };
        if size.0 == 0 || size.1 == 0 {
            return Err(CORRUPT.into());
        }
        let orientation = exif
            .as_ref()
            .and_then(|data| data.get_field(exif::Tag::Orientation, exif::In::PRIMARY))
            .and_then(|field| field.value.get_uint(0))
            .and_then(|n| Orientation::from_exif(n.try_into().ok()?))
            .or_else(|| match &mut decoder {
                Decoder::Still(tiff) if format == ImageFormat::Tiff => tiff.orientation().ok(),
                _ => None,
            })
            .unwrap_or(Orientation::NoTransforms);
        let size = if orientation.to_exif() >= 5 {
            (size.1, size.0)
        } else {
            size
        };
        Ok(Self {
            format: label,
            size,
            orientation,
            exif,
            decoder,
        })
    }

    fn plays(&self, path: &Path) -> Result<Option<u32>, String> {
        // image 将缺少循环标记和无限循环都映射为 Infinite。
        if self.format == Format::Raster(ImageFormat::Gif) {
            let file = File::open(path).map_err(read_error)?;
            let decoder = gif::Decoder::new(BufReader::new(file)).map_err(read_error)?;
            return Ok(match decoder.repeat() {
                gif::Repeat::Finite(n) => Some(u32::from(n) + 1),
                gif::Repeat::Infinite => None,
            });
        }
        Ok(match self.decoder {
            Decoder::Animation(_, LoopCount::Finite(count)) => Some(count.get()),
            Decoder::Animation(_, LoopCount::Infinite) => None,
            _ => Some(1),
        })
    }

    // 适窗浏览只保留能覆盖常用窗口的尺寸，放大时再用原图替换。
    fn fit_limit(&self) -> Option<u32> {
        let (w, h) = self.size;
        let pixels = u64::from(w) * u64::from(h);
        if !(4 * 1024 * 1024..=MAX_BYTES / 4).contains(&pixels) {
            return None;
        }
        let side = w.max(h);
        match &self.decoder {
            Decoder::Jpeg(decoder) if decoder.buffers_all_coefficients() == Some(false) => {
                // 不支持分段的长图也只读底图，避免退回全尺寸分配。
                match side {
                    16384.. => Some(side / 8),
                    8192.. => Some(side / 4),
                    _ => Some(side / 2),
                }
            }
            Decoder::Png(decoder)
                if side >= TEXTURE_LIMIT
                    && self.orientation == Orientation::NoTransforms
                    && png_reader::sequential(decoder) =>
            {
                Some((side / 4).min(TEXTURE_LIMIT))
            }
            _ => None,
        }
    }

    fn frames(
        self,
        target: (u32, u32),
        cancelled: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Frames<'static>, String> {
        if target.0 == 0 || target.1 == 0 {
            return Err("无效的显示尺寸".into());
        }
        let pixels = u64::from(self.size.0) * u64::from(self.size.1);
        let frames = match self.decoder {
            Decoder::Jpeg(mut decoder) => {
                decoder.set_cancel(cancelled);
                single(jpeg::decode(&mut decoder, self.size, target)?)
            }
            _ if pixels > MAX_BYTES / 4 => return Err(TOO_LARGE.into()),
            Decoder::Png(decoder) => {
                let resize = (self.orientation == Orientation::NoTransforms
                    && (self.size.0 > target.0 || self.size.1 > target.1))
                    .then_some(target);
                single(png_reader::decode(*decoder, resize, &cancelled)?)
            }
            Decoder::Pixels(image) => single(image),
            Decoder::Still(decoder) => single(decode_still(decoder)?),
            Decoder::Animation(frames, _) => frames,
        };
        Ok(Frames::new(Box::new(frames.map(move |result| {
            let frame = result?;
            let delay = frame.delay();
            let mut image = DynamicImage::ImageRgba8(frame.into_buffer());
            image.apply_orientation(self.orientation);
            if let Some((w, h)) = intermediate_size((image.width(), image.height()), target) {
                image = image.thumbnail(w, h);
            }
            let image = fit(image, target);
            Ok(image::Frame::from_parts(image.into_rgba8(), 0, 0, delay))
        }))))
    }
}

// image::thumbnail 用 u32 累加像素，极端缩小时先降低采样范围。
fn intermediate_size((w, h): (u32, u32), target: (u32, u32)) -> Option<(u32, u32)> {
    (w / target.0 > 1024 || h / target.1 > 1024).then(|| (w.div_ceil(16), h.div_ceil(16)))
}

fn fit(image: DynamicImage, (w, h): (u32, u32)) -> DynamicImage {
    if image.width() > w || image.height() > h {
        image.thumbnail(w, h)
    } else {
        image
    }
}

fn decode_still(decoder: Box<dyn ImageDecoder>) -> Result<RgbaImage, String> {
    if decoder.total_bytes() > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    if decoder.color_type() != image::ColorType::Rgb8 {
        return Ok(DynamicImage::from_decoder(decoder)
            .map_err(read_error)?
            .into_rgba8());
    }

    let (width, height) = decoder.dimensions();
    let mut image = RgbaImage::new(width, height);
    let pixels: &mut [u8] = &mut image;
    let rgb_len = pixels.len() / 4 * 3;
    decoder
        .read_image(&mut pixels[..rgb_len])
        .map_err(read_error)?;
    expand_rgb8_in_place(pixels);
    Ok(image)
}

fn expand_rgb8_in_place(pixels: &mut [u8]) {
    let count = pixels.len() / 4;
    let mut block = [[0; 3]; 1024];
    for start in (0..count).step_by(block.len()).rev() {
        let end = (start + block.len()).min(count);
        let rgb = &mut block[..end - start];
        rgb.copy_from_slice(&pixels.as_chunks::<3>().0[start..end]);
        let rgba = &mut pixels.as_chunks_mut::<4>().0[start..end];
        for (out, &[r, g, b]) in rgba.iter_mut().zip(rgb.iter()) {
            *out = [r, g, b, 255];
        }
    }
}

fn single(image: RgbaImage) -> Frames<'static> {
    Frames::new(Box::new(std::iter::once(Ok(image::Frame::new(image)))))
}

pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    Source::open(path, || false).ok().map(|source| source.size)
}

pub fn thumbnail(path: &Path, width: u32, height: u32) -> Option<RgbaImage> {
    ThumbnailDecoder::default()
        .decode(path, width, height, RowWindow::FULL, || false)
        .map(|thumbnail| thumbnail.pixels)
}

#[derive(Default)]
pub(crate) struct ThumbnailDecoder {
    large: std::sync::Mutex<()>,
}

impl ThumbnailDecoder {
    pub(crate) fn decode(
        &self,
        path: &Path,
        width: u32,
        height: u32,
        window: RowWindow,
        cancelled: impl Fn() -> bool + Clone + Send + Sync + 'static,
    ) -> Option<Thumbnail> {
        let mut source = Source::open(path, cancelled.clone()).ok()?;
        let target = (width, height);
        if source.orientation == Orientation::NoTransforms
            && let Decoder::Jpeg(decoder) = &mut source.decoder
            && let Some(image) =
                jpeg::row_thumbnail(decoder, source.size, target, window, &cancelled)
        {
            return Some(image);
        }
        // 顺序 JPEG 只保留缩放后的像素，渐进式 JPEG 还要保留原图的系数。
        let pixels = match &source.decoder {
            Decoder::Jpeg(decoder) if decoder.buffers_all_coefficients() == Some(false) => {
                jpeg::scale(decoder, source.size, target).1
            }
            _ => u64::from(source.size.0) * u64::from(source.size.1),
        };
        let _permit = (pixels > 4 * 1024 * 1024).then(|| self.large.lock().unwrap());
        if cancelled() {
            return None;
        }
        let mut frames = source.frames(target, cancelled).ok()?;
        Some(Thumbnail::complete(frames.next()?.ok()?.into_buffer()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FileVersion {
    pub bytes: u64,
    pub modified: SystemTime,
}

impl FileVersion {
    pub fn read(path: &Path) -> Option<Self> {
        let metadata = path.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        Some(Self {
            bytes: metadata.len(),
            modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        })
    }

    fn check(self, path: &Path) -> Result<(), String> {
        if Self::read(path) == Some(self) {
            Ok(())
        } else {
            Err(CHANGED.into())
        }
    }
}

pub fn full_preview(path: &Path, emit: impl FnMut(Frame) -> bool) -> Result<(), String> {
    preview(path, u32::MAX, emit)
}

pub fn preview(
    path: &Path,
    max_side: u32,
    mut emit: impl FnMut(Frame) -> bool,
) -> Result<(), String> {
    preview_versioned(
        path,
        PreviewTarget::Limit(max_side),
        FileVersion::read(path),
        || false,
        |_, frame| emit(frame),
    )
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PreviewTarget {
    Fit,
    // 预读预算只能容纳底图，不能回退到整图解码。
    OverviewOnly,
    Limit(u32),
    Rows { version: FileVersion, band: Band },
}

fn preview_versioned(
    path: &Path,
    target: PreviewTarget,
    initial: Option<FileVersion>,
    cancelled: impl Fn() -> bool + Clone + Send + Sync + 'static,
    mut emit: impl FnMut(FileVersion, Frame) -> bool,
) -> Result<(), String> {
    for version in [initial]
        .into_iter()
        .chain(std::iter::once_with(|| FileVersion::read(path)))
    {
        if cancelled() {
            return Ok(());
        }
        let version = version.ok_or("文件不存在，可能已被移动或删除")?;
        let mut displayed = false;
        let result = Source::open(path, cancelled.clone()).and_then(|source| {
            if cancelled() {
                return Ok(());
            }
            play(path, version, target, source, cancelled.clone(), |frame| {
                displayed = true;
                emit(version, frame)
            })
        });
        if cancelled() {
            return Ok(());
        }
        if displayed || result.is_ok() || version.check(path).is_ok() {
            return result;
        }
    }
    Err(CHANGED.into())
}

fn play(
    path: &Path,
    original: FileVersion,
    target: PreviewTarget,
    mut source: Source,
    cancelled: impl Fn() -> bool + Clone + Send + Sync + 'static,
    mut emit: impl FnMut(Frame) -> bool,
) -> Result<(), String> {
    let capture = status::capture(path, &source);
    let mut status = None;
    let mut remaining = source.plays(path)?;
    let format = source.format;
    let size = source.size;
    let target = match target {
        PreviewTarget::Rows { version, .. } if version != original => {
            PreviewTarget::Limit(u32::MAX)
        }
        _ => target,
    };
    if source.orientation == Orientation::NoTransforms
        && let Decoder::Jpeg(decoder) = &mut source.decoder
        && let Some(pixels) = jpeg::preview(decoder, size, target, &cancelled)
    {
        original.check(path)?;
        if !cancelled() {
            emit(Frame {
                pixels,
                delay: None,
                status: status::text(path, original.bytes, format, &capture, size, size),
                extent: match target {
                    PreviewTarget::Fit | PreviewTarget::OverviewOnly => FrameExtent::Overview {
                        size,
                        row_version: Some(original),
                    },
                    PreviewTarget::Rows { band, .. } => FrameExtent::Rows(band),
                    PreviewTarget::Limit(_) => FrameExtent::Full,
                },
            });
        }
        return Ok(());
    }
    let (max_side, extent) = match target {
        PreviewTarget::OverviewOnly => return Ok(()),
        PreviewTarget::Limit(limit) => (limit, FrameExtent::Full),
        PreviewTarget::Fit if let Some(limit) = source.fit_limit() => (
            limit,
            FrameExtent::Overview {
                size,
                row_version: None,
            },
        ),
        PreviewTarget::Fit | PreviewTarget::Rows { .. } => (u32::MAX, FrameExtent::Full),
    };
    loop {
        if cancelled() {
            return Ok(());
        }
        let mut frames = source.frames((max_side, max_side), cancelled.clone())?;
        let first = frames.next().ok_or(CORRUPT)?.map_err(read_error)?;
        if cancelled() {
            return Ok(());
        }
        let status = status.get_or_insert_with(|| {
            status::text(
                path,
                original.bytes,
                format,
                &capture,
                size,
                if matches!(extent, FrameExtent::Overview { .. }) {
                    size
                } else {
                    first.buffer().dimensions()
                },
            )
        });
        let mut rest = frames.peekable();
        let animated = matches!(rest.peek(), Some(Ok(_)));
        for result in std::iter::once(Ok(first)).chain(rest) {
            if cancelled() {
                return Ok(());
            }
            let Ok(frame) = result else { return Ok(()) };
            original.check(path)?;
            let delay = animated.then(|| {
                let delay = Duration::from(frame.delay());
                if format == Format::Raster(ImageFormat::Gif) && delay < Duration::from_millis(20) {
                    Duration::from_millis(100)
                } else {
                    delay
                }
            });
            if !emit(Frame {
                pixels: frame.into_buffer(),
                delay,
                status: status.clone(),
                extent,
            }) || cancelled()
            {
                return Ok(());
            }
        }
        if !animated || remaining == Some(1) {
            return Ok(());
        }
        remaining = remaining.map(|n| n - 1);
        original.check(path)?;
        source = Source::open(path, cancelled.clone())?;
    }
}
