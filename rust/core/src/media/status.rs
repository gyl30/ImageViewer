use std::{fs::File, io::BufReader, path::Path};

use super::Format;
use exif::{In, Tag, Value};
use image::ImageFormat;

use super::Source;

fn png_reader(path: &Path) -> Option<png::Reader<BufReader<File>>> {
    let file = BufReader::new(File::open(path).ok()?);
    png::Decoder::new_with_limits(
        file,
        png::Limits {
            bytes: 8 * 1024 * 1024,
        },
    )
    .read_info()
    .ok()
}

fn png_text(info: &png::Info<'_>, name: &str) -> Option<String> {
    info.uncompressed_latin1_text
        .iter()
        .find(|chunk| chunk.keyword == name)
        .map(|chunk| chunk.text.clone())
        .or_else(|| {
            info.utf8_text
                .iter()
                .find(|chunk| chunk.keyword == name)?
                .get_text()
                .ok()
        })
        .or_else(|| {
            info.compressed_latin1_text
                .iter()
                .find(|chunk| chunk.keyword == name)?
                .get_text()
                .ok()
        })
}

pub(super) fn capture(path: &Path, source: &Source) -> String {
    let png = if source.format == Format::Raster(ImageFormat::Png) {
        png_reader(path)
    } else {
        None
    };
    let lookup = |tag: Tag, name: &str| {
        source
            .exif
            .as_ref()
            .and_then(|data| {
                let field = data.get_field(tag, In::PRIMARY)?;
                let Value::Ascii(parts) = &field.value else {
                    return None;
                };
                Some(String::from_utf8_lossy(parts.first()?).into_owned())
            })
            .or_else(|| png_text(png.as_ref()?.info(), name))
            .map(|value| value.trim().chars().take(512).collect::<String>())
            .unwrap_or_default()
    };
    let time = [
        (Tag::DateTimeOriginal, "DateTimeOriginal"),
        (Tag::DateTimeDigitized, "DateTimeDigitized"),
        (Tag::DateTime, "DateTime"),
    ]
    .into_iter()
    .map(|(tag, key)| lookup(tag, key))
    .find(|time| time.bytes().any(|b| matches!(b, b'1'..=b'9')))
    .unwrap_or_default();
    let make = lookup(Tag::Make, "Make");
    let mut model = lookup(Tag::Model, "Model");
    if model.is_empty() {
        model = lookup(Tag::Model, "CameraModelName");
    }
    let camera = if model.to_lowercase().starts_with(&make.to_lowercase()) {
        model
    } else {
        format!("{make} {model}").trim_end().to_owned()
    };
    [time, camera]
        .into_iter()
        .filter(|text| !text.is_empty())
        .map(|text| format!(" | {text}"))
        .collect()
}

pub(super) fn text(
    path: &Path,
    bytes: u64,
    format: Format,
    capture: &str,
    original: (u32, u32),
    (w, h): (u32, u32),
) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let format = match format {
        Format::Named(name) => name,
        Format::Raster(ImageFormat::Ico) => "ICO",
        Format::Raster(ImageFormat::Tga) => "TGA",
        Format::Raster(ImageFormat::Pnm) => path
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|ext| {
                ["ppm", "pgm", "pbm", "pam"]
                    .iter()
                    .any(|name| ext.eq_ignore_ascii_case(name))
            })
            .unwrap_or("PNM"),
        Format::Raster(format) => format.to_mime_type().trim_start_matches("image/"),
    }
    .to_uppercase();
    let mut text = format!(
        "{name} | {format} | {w}x{h} | {}{capture}",
        crate::file_size(bytes)
    );
    if original != (w, h) {
        text.push_str(&format!(
            " | 原图 {}x{}，已按内存限制缩小加载",
            original.0, original.1
        ));
    }
    text
}
