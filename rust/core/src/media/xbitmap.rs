use super::{CORRUPT, DOCUMENT_LIMIT, MAX_BYTES, TOO_LARGE, read_error};
use image::{ImageDecoder, Limits};
use image_extras::{icns::IcnsDecoder, wbmp::WbmpDecoder, xbm::XbmDecoder, xpm::XpmDecoder};
use std::{
    fs::File,
    io::{BufRead, BufReader, Cursor, Read},
};

pub(super) fn is_wbmp(input: &mut BufReader<File>) -> Result<bool, String> {
    let length = input.get_ref().metadata().map_err(read_error)?.len();
    let mut header = Cursor::new(input.fill_buf().map_err(read_error)?);
    let Ok(decoder) = WbmpDecoder::new(&mut header) else {
        return Ok(false);
    };
    let (width, height) = decoder.dimensions();
    Ok(width > 0
        && height > 0
        && header.position() + u64::from(width.div_ceil(8)) * u64::from(height) == length)
}

pub(super) fn open(
    ext: &str,
    input: BufReader<File>,
) -> Result<(&'static str, Box<dyn ImageDecoder>), String> {
    let (name, mut decoder): (_, Box<dyn ImageDecoder>) = match ext {
        "xbm" | "xpm" => {
            if input.get_ref().metadata().map_err(read_error)?.len() > DOCUMENT_LIMIT {
                return Err(TOO_LARGE.into());
            }
            let input = input.take(DOCUMENT_LIMIT);
            if ext == "xbm" {
                ("XBM", Box::new(XbmDecoder::new(input).map_err(read_error)?))
            } else {
                ("XPM", Box::new(XpmDecoder::new(input).map_err(read_error)?))
            }
        }
        "icns" => (
            "ICNS",
            Box::new(IcnsDecoder::new(input).map_err(read_error)?),
        ),
        "wbmp" => (
            "WBMP",
            Box::new(WbmpDecoder::new(input).map_err(read_error)?),
        ),
        _ => return Err(CORRUPT.into()),
    };
    if matches!(decoder.dimensions(), (0, _) | (_, 0)) {
        return Err(CORRUPT.into());
    }
    // 除像素外，XPM 的调色板和 ICNS 的内嵌数据也要受解码预算约束。
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_BYTES);
    decoder.set_limits(limits).map_err(|_| TOO_LARGE)?;
    Ok((name, decoder))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::full_preview;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn preview(ext: &str, bytes: &[u8]) -> RgbaImage {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("sample.{ext}"));
        std::fs::write(&path, bytes).unwrap();
        let mut pixels = None;
        full_preview(&path, |frame| {
            assert_eq!(frame.delay, None);
            assert!(frame.status.contains(&format!(" | {ext} | ")));
            pixels = Some(frame.pixels);
            false
        })
        .unwrap();
        pixels.unwrap()
    }

    #[test]
    fn bitmap_bit_order_and_padding_match_each_format() {
        let xbm = preview(
            "XBM",
            b"#define mark_width 9\n#define mark_height 2\n\
              static unsigned char mark_bits[] = { 0x01, 0x01, 0x02, 0x00 };\n",
        );
        let wbmp = preview("WBMP", &[0, 0, 9, 2, 0x7f, 0, 0xbf, 0x80]);
        let expected = RgbaImage::from_fn(9, 2, |x, y| match (x, y) {
            (0 | 8, 0) | (1, 1) => Rgba([0, 0, 0, 255]),
            _ => Rgba([255; 4]),
        });
        assert_eq!(xbm, expected);
        assert_eq!(wbmp, expected);
    }

    #[test]
    fn pixmap_keeps_transparency_named_and_high_precision_colors() {
        let pixels = preview(
            "XPM",
            br#"/* XPM */
static const char *mark[] = {
"3 1 3 1",
"  c None",
". c red",
"+ c #0000FFFF0000",
" .+"
};
"#,
        );
        assert_eq!(pixels.dimensions(), (3, 1));
        assert_eq!(pixels[(0, 0)][3], 0);
        assert_eq!(pixels[(1, 0)].0, [255, 0, 0, 255]);
        assert_eq!(pixels[(2, 0)].0, [0, 255, 0, 255]);
    }

    #[test]
    fn mac_icon_keeps_embedded_png_alpha() {
        let image = RgbaImage::from_pixel(128, 128, Rgba([53, 73, 115, 128]));
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png).unwrap();
        let len = png.position() as u32;
        let mut bytes = b"icns".to_vec();
        bytes.extend((len + 16).to_be_bytes());
        bytes.extend(b"ic07");
        bytes.extend((len + 8).to_be_bytes());
        bytes.extend(png.into_inner());
        assert_eq!(preview("ICNS", &bytes), image);
    }

    #[test]
    fn oversized_inputs_are_rejected_before_display() {
        let dir = tempfile::tempdir().unwrap();
        for ext in ["xbm", "xpm"] {
            let path = dir.path().join(format!("large.{ext}"));
            File::create(&path)
                .unwrap()
                .set_len(DOCUMENT_LIMIT + 1)
                .unwrap();
            assert_eq!(full_preview(&path, |_| panic!()), Err(TOO_LARGE.into()));
        }
        // 分别声明 8192 × 8193 个像素、一亿个调色板条目和 256 MiB 的图标数据。
        for (ext, header) in [
            ("wbmp", &[0, 0, 0xc0, 0, 0xc0, 1][..]),
            (
                "xpm",
                b"/* XPM */\nstatic char *a[] = {\n\"1 1 100000000 8\",\n",
            ),
            ("icns", b"icns\x10\0\0\x10ic07\x10\0\0\x08"),
        ] {
            let path = dir.path().join(format!("large.{ext}"));
            std::fs::write(&path, header).unwrap();
            assert_eq!(full_preview(&path, |_| panic!()), Err(TOO_LARGE.into()));
        }
    }
}
