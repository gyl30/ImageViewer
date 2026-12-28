use super::{
    CORRUPT, Decoder, Format, MAX_BYTES, Orientation, Source, TOO_LARGE, pdf, read_error, svg,
    xbitmap,
};
use std::{
    fs::File,
    io::{BufRead, BufReader, Cursor, Read, Seek, SeekFrom},
};

pub(super) fn has_tga_footer(input: &mut BufReader<File>) -> std::io::Result<bool> {
    let header = input.fill_buf()?;
    if !matches!(header, [_, 0 | 1, 1 | 2 | 3 | 9 | 10 | 11, ..])
        || input.get_ref().metadata()?.len() < 44
    {
        return Ok(false);
    }
    input.seek(SeekFrom::End(-18))?;
    let signature = input.fill_buf()?.starts_with(b"TRUEVISION-XFILE.\0");
    input.rewind()?;
    Ok(signature)
}

pub(super) fn open(ext: &str, mut input: BufReader<File>) -> Result<Source, String> {
    let header = input.fill_buf().map_err(read_error)?;
    let ext = if header.starts_with(b"%PDF-") {
        "pdf"
    } else if header.starts_with(b"icns") {
        "icns"
    } else if header.starts_with(b"#define ") && header.windows(6).any(|s| s == b"_width") {
        "xbm"
    } else if header.starts_with(b"/* XPM */") {
        "xpm"
    } else if header.starts_with(&[0x1f, 0x8b]) || header.windows(4).any(|s| s == b"<svg") {
        "svg"
    } else if header.starts_with(&[0, 0]) && xbitmap::is_wbmp(&mut input)? {
        "wbmp"
    } else {
        ext
    };
    let rendered =
        |name, pixels: super::RgbaImage| (name, pixels.dimensions(), Decoder::Pixels(pixels));
    let (name, size, decoder) = match ext {
        "pdf" => rendered("PDF", pdf::first_page(input)?),
        "svg" | "svgz" => rendered("SVG", svg::read(input)?),
        _ => {
            let (name, decoder) = xbitmap::open(ext, input)?;
            (name, decoder.dimensions(), Decoder::Still(decoder))
        }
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
    mut file: impl Read + Seek,
    limits: image::Limits,
) -> Result<Box<dyn image::ImageDecoder>, String> {
    let mut header = [0; 22];
    file.read_exact(&mut header).map_err(read_error)?;
    let count = u16::from_le_bytes([header[4], header[5]]);
    let length = u32::from_le_bytes(header[14..18].try_into().unwrap());
    let offset = u32::from_le_bytes(header[18..22].try_into().unwrap());
    if count == 0 || offset < 6 + 16 * u32::from(count) || length < 8 {
        return Err(CORRUPT.into());
    }
    if u64::from(length) > MAX_BYTES {
        return Err(TOO_LARGE.into());
    }
    file.seek(SeekFrom::Start(offset.into()))
        .map_err(read_error)?;
    // Qt 展示首项，image 默认会挑位深和尺寸最大的图。
    header[4..6].copy_from_slice(&1u16.to_le_bytes());
    header[18..22].copy_from_slice(&22u32.to_le_bytes());
    let mut bytes = header.to_vec();
    file.take(length.into())
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() - header.len() != length as usize {
        return Err(CORRUPT.into());
    }
    let payload = &bytes[header.len()..];
    if payload.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut png = Cursor::new(bytes);
        png.set_position(header.len() as u64);
        return Ok(Box::new(
            image::codecs::png::PngDecoder::with_limits(png, limits).map_err(read_error)?,
        ));
    }
    if payload.starts_with(&40u32.to_le_bytes())
        && payload.get(14..20) == Some(&[32, 0, 0, 0, 0, 0])
    {
        // 32 位未压缩 DIB 自带透明度，Qt 忽略其后的单色 AND 蒙版。
        let [width, height] =
            [header[6], header[7]].map(|n| if n == 0 { 256 } else { u32::from(n) });
        let image = 40 + width * height * 4;
        let mask = width.div_ceil(32) * 4 * height;
        if length == image + mask {
            bytes[14..18].copy_from_slice(&image.to_le_bytes());
        }
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Ico);
    reader.limits(limits);
    Ok(Box::new(reader.into_decoder().map_err(read_error)?))
}

#[cfg(test)]
mod tests {
    use crate::media::full_preview;
    use image::{ImageFormat, Rgb, RgbImage, RgbaImage};
    use std::io::Cursor;

    fn preview(entries: &[(u8, u16, Vec<u8>)]) -> RgbaImage {
        let mut bytes = vec![0, 0, 1, 0];
        bytes.extend((entries.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * entries.len() as u32;
        for (size, depth, data) in entries {
            bytes.extend([*size, *size, 0, 0, 1, 0]);
            bytes.extend(depth.to_le_bytes());
            bytes.extend((data.len() as u32).to_le_bytes());
            bytes.extend(offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (_, _, data) in entries {
            bytes.extend(data);
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sizes.ico");
        std::fs::write(&path, bytes).unwrap();
        let mut pixels = None;
        full_preview(&path, |frame| {
            assert!(frame.status.contains(" | ICO | "));
            pixels = Some(frame.pixels);
            false
        })
        .unwrap();
        pixels.unwrap()
    }

    #[test]
    fn ico_previews_the_first_entry_even_if_later_icons_are_larger() {
        let png = |size, color| {
            let mut data = Cursor::new(Vec::new());
            RgbImage::from_pixel(size, size, Rgb(color))
                .write_to(&mut data, ImageFormat::Png)
                .unwrap();
            (size as u8, 24, data.into_inner())
        };
        let mut entries = [png(16, [255, 0, 0]), png(64, [0, 0, 255])];
        for (side, color) in [(16, [255, 0, 0, 255]), (64, [0, 0, 255, 255])] {
            let pixels = preview(&entries);
            assert_eq!(pixels.dimensions(), (side, side));
            assert_eq!(pixels[(0, 0)].0, color);
            entries.reverse();
        }
    }

    #[test]
    fn ico_cannot_read_past_the_declared_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("short.ico");
        let mut bytes = vec![
            0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0, 24, 0, 8, 0, 0, 0, 22, 0, 0, 0,
        ];
        let mut png = Cursor::new(Vec::new());
        RgbImage::new(1, 1)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        bytes.extend(png.into_inner());
        std::fs::write(&path, bytes).unwrap();
        assert!(full_preview(&path, |_| panic!()).is_err());
    }

    #[test]
    fn ico_uses_dib_alpha_for_32_bit_images_and_mask_for_24_bit_images() {
        for (depth, alpha) in [(32u16, 128), (24, 0)] {
            let mut dib = vec![0; 40];
            dib[0] = 40;
            dib[4] = 1;
            dib[8] = 2;
            dib[12] = 1;
            dib[14] = depth as u8;
            dib.extend([0, 0, 255, 128, 0x80, 0, 0, 0]);
            let pixels = preview(&[(1, depth, dib)]);
            assert_eq!(pixels[(0, 0)][3], alpha);
        }
    }
}
