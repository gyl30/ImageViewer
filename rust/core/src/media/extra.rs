use super::{CORRUPT, MAX_BYTES, TOO_LARGE, read_error};
use image::RgbaImage;
use resvg::{tiny_skia, usvg};
use std::io::{BufRead, Read, Seek, SeekFrom};

pub(super) fn icon(
    mut file: impl BufRead + Seek + 'static,
    limits: image::Limits,
) -> Result<Box<dyn image::ImageDecoder>, String> {
    // image 的 ICO 解码器只接受 RGBA 的内嵌 PNG。单图标直接交给 PNG 解码器也能保留 RGB。
    let mut header = [0; 22];
    file.read_exact(&mut header).map_err(read_error)?;
    if header[4..6] == [1, 0] {
        let offset = u32::from_le_bytes(header[18..22].try_into().unwrap());
        file.seek(SeekFrom::Start(offset.into()))
            .map_err(read_error)?;
        if file
            .fill_buf()
            .map_err(read_error)?
            .starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Ok(Box::new(
                image::codecs::png::PngDecoder::with_limits(file, limits).map_err(read_error)?,
            ));
        }
    }
    file.rewind().map_err(read_error)?;
    let mut reader = image::ImageReader::with_format(file, image::ImageFormat::Ico);
    reader.limits(limits);
    Ok(Box::new(reader.into_decoder().map_err(read_error)?))
}

pub(super) fn read(ext: &str, input: impl Read) -> Result<(&'static str, RgbaImage), String> {
    let name = match ext {
        "svg" => "SVG",
        #[cfg(target_os = "linux")]
        "xpm" => "XPM",
        #[cfg(target_os = "linux")]
        "xbm" => "XBM",
        _ => return Err(CORRUPT.into()),
    };
    const TEXT_LIMIT: u64 = 16 * 1024 * 1024;
    let mut data = Vec::new();
    input
        .take(TEXT_LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(read_error)?;
    if data.len() as u64 > TEXT_LIMIT {
        return Err(TOO_LARGE.into());
    }
    #[cfg(target_os = "linux")]
    if ext != "svg" {
        return bitmap(ext, &data).map(|pixels| (name, pixels));
    }
    svg(&data).map(|pixels| (name, pixels))
}

fn svg(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let xml = std::str::from_utf8(bytes).map_err(read_error)?;
    if xml.contains("<text") {
        use std::sync::{Arc, OnceLock};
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

#[cfg(target_os = "linux")]
fn bitmap(ext: &str, bytes: &[u8]) -> Result<RgbaImage, String> {
    use gdk_pixbuf::{PixbufLoader, prelude::*};
    let loader = PixbufLoader::with_type(ext).map_err(read_error)?;
    loader.connect_size_prepared(|loader, w, h| {
        if i64::from(w) * i64::from(h) > (MAX_BYTES / 4) as i64 {
            loader.set_size(0, 0);
        }
    });
    let write = loader.write(bytes);
    let close = loader.close();
    write.and(close).map_err(read_error)?;
    let buffer = loader.pixbuf().ok_or(CORRUPT)?;
    let (w, h) = (buffer.width() as u32, buffer.height() as u32);
    if u64::from(w) * u64::from(h) > MAX_BYTES / 4 {
        return Err(TOO_LARGE.into());
    }
    let stride = buffer.rowstride() as usize;
    let channels = buffer.n_channels() as usize;
    let pixels = buffer.read_pixel_bytes();
    let mut image = RgbaImage::new(w, h);
    for (row, data) in image.rows_mut().zip(pixels.chunks(stride)) {
        for (pixel, color) in row.zip(data.chunks_exact(channels)) {
            *pixel = image::Rgba([
                color[0],
                color[1],
                color[2],
                color.get(3).copied().unwrap_or(255),
            ]);
        }
    }
    Ok(image)
}
