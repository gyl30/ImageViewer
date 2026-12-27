use super::{Decoder, Format, Orientation, Source, read_error, svg, xbitmap};
use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom},
};

pub(super) fn open(ext: &str, mut input: BufReader<File>) -> Result<Source, String> {
    let header = input.fill_buf().map_err(read_error)?;
    let ext = if header.starts_with(b"icns") {
        "icns"
    } else if header.starts_with(b"/* XPM */") {
        "xpm"
    } else if header.starts_with(&[0x1f, 0x8b]) || header.windows(4).any(|s| s == b"<svg") {
        "svg"
    } else {
        ext
    };
    let (name, size, decoder) = if matches!(ext, "svg" | "svgz") {
        let pixels = svg::read(input)?;
        ("SVG", pixels.dimensions(), Decoder::Pixels(pixels))
    } else {
        let (name, decoder) = xbitmap::open(ext, input)?;
        (name, decoder.dimensions(), Decoder::Still(decoder))
    };
    Ok(Source {
        format: Format::Named(name),
        size,
        orientation: Orientation::NoTransforms,
        exif: None,
        decoder,
    })
}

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
