use super::{CORRUPT, MAX_BYTES, TEXT_LIMIT, TOO_LARGE, read_error};
use image::{ImageFormat, ImageReader, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::{
    io::{Cursor, Read},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

fn bounded(input: impl Read) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    input
        .take(TEXT_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(read_error)?;
    if data.len() as u64 > TEXT_LIMIT {
        return Err(TOO_LARGE.into());
    }
    Ok(data)
}

pub(super) fn read(input: impl Read) -> Result<RgbaImage, String> {
    let mut data = bounded(input)?;
    if data.starts_with(&[0x1f, 0x8b]) {
        data = bounded(flate2::read::GzDecoder::new(data.as_slice()))?;
    }
    svg(&data)
}

// 仅允许内嵌位图。整份文档共用一个像素预算，避免多张位图分别耗尽内存。
fn embedded(data: Arc<Vec<u8>>, remaining: &AtomicU64) -> Option<usvg::ImageKind> {
    let format = image::guess_format(&data).ok()?;
    let kind = match format {
        ImageFormat::Png => usvg::ImageKind::PNG,
        ImageFormat::Jpeg => usvg::ImageKind::JPEG,
        ImageFormat::Gif => usvg::ImageKind::GIF,
        ImageFormat::WebP => usvg::ImageKind::WEBP,
        _ => return None,
    };
    let (w, h) = ImageReader::with_format(Cursor::new(data.as_slice()), format)
        .into_dimensions()
        .ok()?;
    remaining
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            n.checked_sub(u64::from(w) * u64::from(h))
        })
        .ok()?;
    Some(kind(data))
}

fn svg(bytes: &[u8]) -> Result<RgbaImage, String> {
    let remaining = AtomicU64::new(MAX_BYTES / 4);
    let mut options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, data, _| embedded(data, &remaining)),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let xml = std::str::from_utf8(bytes).map_err(read_error)?;
    if xml.contains("<text") {
        static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
        options.fontdb = FONTS
            .get_or_init(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                Arc::new(db)
            })
            .clone();
        options.font_family = options
            .fontdb
            .family_name(&usvg::fontdb::Family::SansSerif)
            .to_owned();
    }
    let tree = usvg::Tree::from_str(xml, &options).map_err(read_error)?;
    let size = tree.size().to_int_size();
    let (w, h) = (size.width(), size.height());
    if u64::from(w) * u64::from(h) > MAX_BYTES / 4 {
        return Err(TOO_LARGE.into());
    }
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or(TOO_LARGE)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    RgbaImage::from_raw(w, h, pixmap.take_demultiplied()).ok_or_else(|| CORRUPT.into())
}
