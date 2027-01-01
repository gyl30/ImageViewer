use super::*;
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/release/fixtures")
        .join(name)
}

#[test]
fn gallery_and_preview_support_five_formats() {
    for suffix in ["jpg", "png", "gif", "bmp", "webp"] {
        let name = format!("color.{suffix}");
        let path = fixture(&name);
        assert_eq!(dimensions(&path), Some((128, 96)), "{name}");
        assert_eq!(
            thumbnail(&path, 32, 32).unwrap().dimensions(),
            (32, 24),
            "{name}"
        );
        let mut frames = 0;
        preview(&path, 1024, |frame| {
            assert_eq!(frame.pixels.dimensions(), (128, 96));
            assert_eq!(
                frame.delay,
                (suffix == "gif").then_some(Duration::from_millis(100))
            );
            assert!(frame.status.starts_with(&name));
            assert!(frame.status.contains(" | 128x96 | "));
            frames += 1;
            frames < 3
        })
        .unwrap();
        assert_eq!(frames, if suffix == "gif" { 3 } else { 1 });
    }
}

#[test]
fn fit_preserves_source_geometry_and_full_resolution_on_zoom() {
    let dir = tempfile::tempdir().unwrap();
    for (name, size, divisor) in [
        ("photo.jpg", (2304, 1856), 2),
        ("tall.png", (512, 8192), 4),
        ("panorama.png", (65536, 64), 8),
    ] {
        let path = dir.path().join(name);
        image::RgbImage::from_pixel(size.0, size.1, image::Rgb([23, 97, 188]))
            .save(&path)
            .unwrap();
        let decode = |target| {
            let mut result = None;
            preview_versioned(
                &path,
                target,
                FileVersion::read(&path),
                || false,
                |_, frame| {
                    result = Some(frame);
                    false
                },
            )
            .unwrap();
            result.unwrap()
        };
        let fit = decode(PreviewTarget::Fit);
        assert_eq!(
            fit.pixels.dimensions(),
            (size.0 / divisor, size.1 / divisor)
        );
        assert!(
            matches!(fit.extent, FrameExtent::Overview { size: original, row_version: None } if original == size)
        );
        let full = decode(PreviewTarget::Limit(u32::MAX));
        assert!(matches!(full.extent, FrameExtent::Full));
        assert_eq!(full.pixels.dimensions(), size);
        assert_eq!(fit.status, full.status);
        assert_eq!(fit.pixels.get_pixel(0, 0), full.pixels.get_pixel(0, 0));
    }
}

#[test]
fn rgb_previews_and_thumbnails_preserve_every_channel() {
    let dir = tempfile::tempdir().unwrap();
    for (width, height) in [(1, 1), (341, 3), (32, 32), (205, 5), (257, 13)] {
        let rgb = image::RgbImage::from_fn(width, height, |x, y| {
            let [lo, hi, ..] = (y * width + x).to_le_bytes();
            image::Rgb([lo, hi, lo.wrapping_mul(17) ^ hi])
        });
        let expected = RgbaImage::from_fn(width, height, |x, y| {
            let [r, g, b] = rgb[(x, y)].0;
            image::Rgba([r, g, b, 255])
        });
        let target = (width.min(17), height.min(5));
        let small = DynamicImage::ImageRgba8(expected.clone())
            .thumbnail(target.0, target.1)
            .into_rgba8();
        for name in ["rgb.png", "rgb.bmp"] {
            let path = dir.path().join(name);
            rgb.save(&path).unwrap();
            let mut decoded = None;
            full_preview(&path, |frame| {
                decoded = Some(frame.pixels);
                false
            })
            .unwrap();
            assert_eq!(decoded.as_ref(), Some(&expected), "{name} {width}x{height}");
            assert_eq!(thumbnail(&path, target.0, target.1).as_ref(), Some(&small));
        }
    }
}

#[test]
fn png_previews_and_thumbnails_match_resizing_decoded_rgba() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gradient.png");
    let source = DynamicImage::ImageRgba16(image::ImageBuffer::from_fn(32, 32, |x, y| {
        let n = (32 * y + x) as u16;
        image::Rgba([n * 61, !n, n.wrapping_mul(997), n.wrapping_mul(509)])
    }));
    for image in [
        DynamicImage::ImageRgb8(source.to_rgb8()),
        DynamicImage::ImageRgba8(source.to_rgba8()),
        DynamicImage::ImageRgb16(source.to_rgb16()),
        source,
    ] {
        image.save(&path).unwrap();
        let color = image.color();
        let decoded = DynamicImage::ImageRgba8(image::open(&path).unwrap().into_rgba8());
        // image 0.25 将 32 缩到 28 时，浮点取整会重复采样第 9 行并跳过第 25 行。
        for side in [1, 7, 28, 32] {
            let expected = decoded.thumbnail(side, side).into_rgba8();
            let mut actual = None;
            preview(&path, side, |frame| {
                actual = Some(frame.pixels);
                false
            })
            .unwrap();
            assert_eq!(actual.as_ref(), Some(&expected), "{color:?} {side}");
            assert_eq!(
                thumbnail(&path, side, side),
                Some(expected),
                "{color:?} {side}"
            );
        }
    }
}

#[test]
fn tiny_png_thumbnail_matches_two_stage_reduction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    let image = DynamicImage::ImageRgba8(RgbaImage::from_fn(1040, 16, |x, _| {
        let red = u8::from(x < 640 && x % 16 < 8);
        image::Rgba([red, 0, 0, 255])
    }));
    image.save(&path).unwrap();
    let expected = image.thumbnail(65, 1).thumbnail(1, 1).into_rgba8();
    assert_ne!(expected, image.thumbnail(1, 1).into_rgba8());
    assert_eq!(thumbnail(&path, 1, 1), Some(expected));
}

#[test]
fn truncated_png_never_emits_a_partial_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial.png");
    let data = fs::read(fixture("color.png")).unwrap();
    for end in [data.len() / 2, data.len() - 12] {
        fs::write(&path, &data[..end]).unwrap();
        assert_eq!(dimensions(&path), Some((128, 96)));
        assert!(thumbnail(&path, 16, 16).is_none());
        assert!(preview(&path, 16, |_| panic!()).is_err());
        assert!(full_preview(&path, |_| panic!()).is_err());
    }
}

#[test]
fn truncated_rgb_pixels_are_never_displayed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial.bmp");
    image::RgbImage::new(33, 32).save(&path).unwrap();
    let file = File::options().write(true).open(&path).unwrap();
    file.set_len(file.metadata().unwrap().len() - 100).unwrap();
    drop(file);
    assert_eq!(dimensions(&path), Some((33, 32)));
    assert!(thumbnail(&path, 16, 16).is_none());
    assert!(full_preview(&path, |_| panic!()).is_err());
}

#[test]
fn cancellation_during_open_is_silent() {
    let path = fixture("color.png");
    let opened = Arc::new(AtomicBool::new(false));
    let check = opened.clone();
    preview_versioned(
        &path,
        PreviewTarget::Limit(u32::MAX),
        FileVersion::read(&path),
        move || check.swap(true, Ordering::Relaxed),
        |_, _| panic!("已取消的预览不应产生图片"),
    )
    .unwrap();
    assert!(opened.load(Ordering::Relaxed));
}

#[test]
fn jpeg_across_buffer_boundaries_matches_in_memory_decode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strip.jpg");
    let pixels = image::RgbImage::from_fn(137, 1003, |x, y| {
        image::Rgb([(x * 17) as u8, (x ^ y) as u8, (y * 29) as u8])
    });
    pixels.save(&path).unwrap();
    let data = fs::read(&path).unwrap();
    let expected = image::load_from_memory(&data).unwrap().into_rgba8();
    assert_eq!(thumbnail(&path, 137, 1003).unwrap(), expected);
}

#[test]
fn cancelling_after_open_stops_buffered_jpeg_decode() {
    let path = fixture("color.jpg");
    let source = Source::open(&path, || false).unwrap();
    assert!(source.frames((u32::MAX, u32::MAX), || true).is_err());
}

#[test]
fn cancelling_after_open_stops_further_reads() {
    let path = fixture("color.bmp");
    let cancelled = Arc::new(AtomicBool::new(false));
    let check = cancelled.clone();
    let source = Source::open(&path, move || check.load(Ordering::Relaxed)).unwrap();
    cancelled.store(true, Ordering::Relaxed);
    assert!(source.frames((u32::MAX, u32::MAX), || false).is_err());
}

#[test]
fn cancelling_during_png_decode_discards_partial_pixels() {
    use std::sync::atomic::AtomicUsize;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.png");
    for image in [
        DynamicImage::new_rgb8(64, 512),
        DynamicImage::new_rgba8(64, 512),
        DynamicImage::new_rgba16(64, 512),
    ] {
        image.save(&path).unwrap();
        let input = input::open(&path, || false).unwrap();
        assert!(fs::metadata(&path).unwrap().len() <= input.capacity() as u64);
        for side in [16, u32::MAX] {
            let polls = Arc::new(AtomicUsize::new(0));
            let check = polls.clone();
            preview_versioned(
                &path,
                PreviewTarget::Limit(side),
                FileVersion::read(&path),
                move || check.fetch_add(1, Ordering::Relaxed) >= 16,
                |_, _| panic!("行间取消后不应发送图片"),
            )
            .unwrap();
            assert!(polls.load(Ordering::Relaxed) > 16);
        }
    }
}

#[test]
fn cancelling_animation_stops_after_the_displayed_frame() {
    let path = fixture("color.gif");
    let cancelled = Arc::new(AtomicBool::new(false));
    let check = cancelled.clone();
    preview_versioned(
        &path,
        PreviewTarget::Limit(u32::MAX),
        FileVersion::read(&path),
        move || check.load(Ordering::Relaxed),
        |_, _| {
            assert!(
                !cancelled.swap(true, Ordering::Relaxed),
                "已取消的动画不应再发送帧"
            );
            true
        },
    )
    .unwrap();
    assert!(cancelled.load(Ordering::Relaxed));
}

#[test]
fn broken_file_is_not_displayed() {
    let path = fixture("corrupt.png");
    assert_eq!(dimensions(&path), None);
    assert!(thumbnail(&path, 32, 32).is_none());
    assert!(preview(&path, 1024, |_| panic!()).is_err());
}

#[test]
fn changed_animation_stops_before_sending_stale_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("replace.gif");
    for replace_at in 1..=6 {
        fs::copy(fixture("color.gif"), &path).unwrap();
        let mut count = 0;
        let result = preview(&path, 2048, |_| {
            count += 1;
            if count == replace_at {
                fs::write(&path, b"replaced").unwrap();
            }
            count <= replace_at
        });
        assert!(result.is_err());
        assert_eq!(count, replace_at);
    }
}

proptest::proptest! {
    #[test]
    fn streaming_rows_match_full_image_thumbnails(
        width in 1u32..=193, height in 1u32..=197,
        target_width in 1u32..=193, target_height in 1u32..=197,
        start in 0u32..1000, length in 1u32..250,
    ) {
        let target = (width.min(target_width), height.min(target_height));
        let pixels = RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([x as u8, y as u8, (x * y) as u8, (x ^ y) as u8])
        });
        let mut input = pixels.chunks_exact(width as usize * 4);
        let actual = rows::thumbnail((width, height), target, |row| {
            row.copy_from_slice(input.next().unwrap());
            Ok(())
        }).unwrap();
        proptest::prop_assert!(input.next().is_none());

        let visible = start as f32 / 1000.0..(start + length).min(1000) as f32 / 1000.0;
        let range = rows::RowWindow::around(&visible).rows(actual.height());
        let band = rows::band((width, height), actual.dimensions(), range.clone(), |y, row| {
            let offset = y * width as usize * 4;
            row.copy_from_slice(&pixels.as_raw()[offset..offset + width as usize * 4]);
            Ok(())
        }).unwrap();
        let stride = actual.width() as usize * 4;
        let crop = &actual.as_raw()[range.start as usize * stride..range.end as usize * stride];
        proptest::prop_assert!(band.as_raw().as_slice() == crop);

        let expected = DynamicImage::ImageRgba8(pixels).thumbnail(target.0, target.1);
        proptest::prop_assert_eq!(actual.dimensions(), (expected.width(), expected.height()));
        proptest::prop_assert!(actual.as_raw().as_slice() == expected.as_bytes());
    }

    #[test]
    fn file_size_rounding_is_nearest_with_ties_up(bytes in proptest::prop_oneof![
        0u64..2_097_153, proptest::num::u64::ANY
    ]) {
        let text = crate::file_size(bytes);
        if bytes < 1024 {
            proptest::prop_assert_eq!(text, format!("{bytes} B"));
        } else {
            let (unit, divisor, digits) = if bytes < 1_048_576 { ("KB", 1024, 1) } else { ("MB", 1_048_576, 2) };
            let (number, label) = text.split_once(' ').unwrap();
            proptest::prop_assert_eq!(label, unit);
            proptest::prop_assert_eq!(number.split_once('.').unwrap().1.len(), digits);
            let scaled = number.replace('.', "").parse::<i128>().unwrap();
            let error = scaled * divisor - i128::from(bytes) * 10i128.pow(digits as u32);
            proptest::prop_assert!(-divisor < 2 * error && 2 * error <= divisor);
        }
    }

    #[test]
    fn gif_delays_match_qt_for_each_frame(ticks in proptest::collection::vec(0u16..=30, 2..9)) {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("animation.gif");
        let mut encoder = image::codecs::gif::GifEncoder::new(File::create(&path)?);
        for (i, &tick) in ticks.iter().enumerate() {
            encoder.encode_frame(image::Frame::from_parts(
                RgbaImage::from_pixel(2, 2, image::Rgba([i as u8, 0, 0, 255])), 0, 0,
                image::Delay::from_numer_denom_ms(u32::from(tick) * 10, 1),
            )).unwrap();
        }
        drop(encoder);
        let mut delays = Vec::new();
        full_preview(&path, |frame| {
            delays.push(frame.delay.unwrap().as_millis());
            delays.len() <= ticks.len()
        }).unwrap();
        let expected: Vec<_> = ticks.iter().map(|&t| if t <= 1 { 100 } else { u128::from(t) * 10 }).collect();
        proptest::prop_assert_eq!(delays, expected);
    }

    #[test]
    fn png_metadata_and_literal_filename(
        stem in "[a-zA-Z0-9%&,中_ ]{1,16}",
        make in "[A-Z][a-z]{1,6}",
        number in 1u32..10000,
        include_make in proptest::bool::ANY,
    ) {
        let dir = tempfile::tempdir()?;
        let file = format!("text%2{stem}.png");
        let path = dir.path().join(&file);
        let mut encoder = png::Encoder::new(File::create(&path)?, 1, 1);
        let model = if include_make { format!("{make} X{number}") } else { format!("X{number}") };
        let time = "2024:01:02 03:04:05";
        encoder.add_text_chunk("DateTimeOriginal".into(), "0000:00:00 00:00:00".into())?;
        encoder.add_text_chunk("DateTimeDigitized".into(), "    :  :     :  :  ".into())?;
        encoder.add_text_chunk("DateTime".into(), time.into())?;
        encoder.add_itxt_chunk("Make".into(), make.clone())?;
        encoder.add_ztxt_chunk("Model".into(), model)?;
        encoder.write_header()?.write_image_data(&[255])?;
        let mut status = String::new();
        preview(&path, 2048, |frame| {
            status = frame.status;
            false
        }).map_err(proptest::test_runner::TestCaseError::fail)?;
        let bytes = path.metadata()?.len();
        proptest::prop_assert_eq!(status, format!("{file} | PNG | 1x1 | {bytes} B | {time} | {make} X{number}"));
    }
}

#[test]
fn exif_orientation_agrees_in_gallery_thumbnail_and_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("camera.jpg");
    let jpeg = fs::read(fixture("color.jpg")).unwrap();
    let mut data = b"\xff\xd8\xff\xe1\x00\x3aExif\0\0II\x2a\0\x08\0\0\0\x03\0".to_vec();
    data.extend_from_slice(b"\x0f\x01\x02\0\x04\0\0\0Abc\0");
    data.extend_from_slice(b"\x10\x01\x02\0\x04\0\0\0X10\0");
    for orientation in 1..=8 {
        let mut data = data.clone();
        data.extend_from_slice(b"\x12\x01\x03\0\x01\0\0\0");
        data.extend_from_slice(&[orientation, 0, 0, 0]);
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&jpeg[2..]);
        fs::write(&path, data).unwrap();
        let (w, h) = if orientation >= 5 {
            (96, 128)
        } else {
            (128, 96)
        };
        assert_eq!(dimensions(&path), Some((w, h)));
        assert_eq!(
            thumbnail(&path, 32, 32).unwrap().dimensions(),
            (w / 4, h / 4)
        );
        let mut frames = Vec::new();
        preview(&path, 64, |frame| {
            frames.push(frame);
            false
        })
        .unwrap();
        assert_eq!(frames[0].pixels.dimensions(), (w / 2, h / 2));
        assert!(
            frames[0]
                .status
                .contains(&format!(" | Abc X10 | 原图 {w}x{h}"))
        );
    }
}

#[test]
fn progressive_jpeg_keeps_the_coefficient_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("progressive.jpg");
    let mut data = fs::read(fixture("color.jpg")).unwrap();
    let frame = data.windows(2).position(|s| s == [0xff, 0xc0]).unwrap();
    data[frame + 1] = 0xc2;
    data[frame + 5..frame + 9].copy_from_slice(&[0x40, 0, 0x48, 0]);
    let scan = data.windows(2).position(|s| s == [0xff, 0xda]).unwrap();
    let end = scan + 2 + usize::from(u16::from_be_bytes([data[scan + 2], data[scan + 3]]));
    data[end - 2] = 0;
    fs::write(&path, &data[..end]).unwrap();
    assert_eq!(dimensions(&path), Some((18432, 16384)));
    assert_eq!(preview(&path, 8192, |_| panic!()).unwrap_err(), TOO_LARGE);
}

#[test]
fn large_gif_is_rejected_before_allocating_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("huge.gif");
    let mut gif = fs::read(fixture("color.gif")).unwrap();
    gif[6..10].fill(0xff);
    fs::write(&path, gif).unwrap();
    assert_eq!(dimensions(&path), Some((65535, 65535)));
    assert!(thumbnail(&path, 32, 32).is_none());
    assert!(preview(&path, 1024, |_| panic!()).is_err());
}

#[test]
fn gif_loop_count_distinguishes_absent_marker_from_one_repeat() {
    use image::codecs::gif::{GifEncoder, Repeat};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("finite.gif");
    for repeats in [0, 1] {
        let mut encoder = GifEncoder::new(File::create(&path).unwrap());
        encoder.set_repeat(Repeat::Finite(repeats)).unwrap();
        for value in [0, 255] {
            let image = RgbaImage::from_pixel(2, 2, image::Rgba([value, 0, 0, 255]));
            encoder.encode_frame(image::Frame::new(image)).unwrap();
        }
        drop(encoder);
        let mut values = Vec::new();
        preview(&path, 64, |frame| {
            values.push(frame.pixels.get_pixel(0, 0)[0]);
            values.len() < 5
        })
        .unwrap();
        assert_eq!(values, [0, 255].repeat(usize::from(repeats) + 1));
    }
}

#[test]
fn greyscale_jpeg_keeps_opaque_alpha_at_every_scale() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grey.jpg");
    image::GrayImage::from_pixel(83, 61, image::Luma([120]))
        .save(&path)
        .unwrap();
    for size in [10, 20, 30, 40, 50, 60, 70, 80, 90] {
        let image = thumbnail(&path, size, size).unwrap();
        assert_eq!(image.width(), size.min(83));
        assert!(
            image
                .pixels()
                .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255)
        );
    }
}

#[test]
fn animated_webp_respects_delays_and_loop_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("animation.webp");
    let webp = fs::read(fixture("color.webp")).unwrap();
    let vp8 = &webp[12..];
    let mut data =
        b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0\x7f\0\0\x5f\0\0ANIM\x06\0\0\0\0\0\0\0\x01\0"
            .to_vec();
    for delay in [0, 5, 10, 30, 80] {
        data.extend_from_slice(b"ANMF");
        data.extend_from_slice(&(16 + vp8.len() as u32).to_le_bytes());
        data.extend_from_slice(&[0, 0, 0, 0, 0, 0, 127, 0, 0, 95, 0, 0, delay, 0, 0, 0]);
        data.extend_from_slice(vp8);
    }
    let len = data.len() as u32 - 8;
    data[4..8].copy_from_slice(&len.to_le_bytes());
    fs::write(&path, data).unwrap();
    let mut delays = Vec::new();
    preview(&path, 1024, |frame| {
        delays.push(frame.delay.unwrap().as_millis());
        delays.len() < 6
    })
    .unwrap();
    assert_eq!(delays, [0, 5, 10, 30, 80]);
}

#[test]
fn a_truncated_gif_keeps_its_first_complete_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial.gif");
    let mut data = fs::read(fixture("color.gif")).unwrap();
    data.truncate(data.len() - 32);
    fs::write(&path, data).unwrap();
    let mut count = 0;
    preview(&path, 128, |frame| {
        assert_eq!(frame.delay, None);
        count += 1;
        count < 2
    })
    .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn short_gif_frames_use_the_qt_playback_delay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fast.gif");
    let mut encoder = image::codecs::gif::GifEncoder::new(File::create(&path).unwrap());
    for ms in [0, 10, 20, 30, 100] {
        let pixels = RgbaImage::from_pixel(2, 2, image::Rgba([ms as u8, 0, 0, 255]));
        encoder
            .encode_frame(image::Frame::from_parts(
                pixels,
                0,
                0,
                image::Delay::from_numer_denom_ms(ms, 1),
            ))
            .unwrap();
    }
    drop(encoder);
    let mut delays = Vec::new();
    full_preview(&path, |frame| {
        delays.push(frame.delay.unwrap().as_millis());
        delays.len() < 6
    })
    .unwrap();
    assert_eq!(delays, [100, 100, 20, 30, 100]);
}

#[test]
fn file_sizes_round_halfway_values_up() {
    for (bytes, expected) in [
        (1023, "1023 B"),
        (1280, "1.3 KB"),
        (2304, "2.3 KB"),
        (1048575, "1024.0 KB"),
        (1048576, "1.00 MB"),
        (1179648, "1.13 MB"),
    ] {
        assert_eq!(crate::file_size(bytes), expected);
    }
}

#[test]
fn direct_open_reads_tiff_icon_and_portable_pixmap() {
    let dir = tempfile::tempdir().unwrap();
    for suffix in ["tiff", "ico", "pam"] {
        let path = dir.path().join(format!("red.{suffix}"));
        let image = image::RgbImage::from_pixel(16, 16, image::Rgb([223, 17, 31]));
        image.save(&path).unwrap();
        let mut frames = 0;
        full_preview(&path, |frame| {
            frames += 1;
            assert_eq!(frame.pixels.dimensions(), (16, 16));
            assert_eq!(frame.pixels[(8, 8)].0, [223, 17, 31, 255]);
            assert!(
                frame
                    .status
                    .contains(&format!(" | {} | ", suffix.to_uppercase()))
            );
            false
        })
        .unwrap();
        assert_eq!(frames, 1);
    }
}

#[test]
fn svg_preview_preserves_alpha_and_ignores_external_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("banner.SVG");
    let external = dir.path().join("external.svg");
    fs::write(&external, r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="blue"/></svg>"#).unwrap();
    fs::write(&path, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="20" height="10">
        <image xlink:href="{}" width="20" height="10"/>
        <rect width="10" height="10" fill="red" opacity="0.5"/></svg>"#, external.display())).unwrap();
    let mut seen = false;
    full_preview(&path, |frame| {
        seen = true;
        assert_eq!(frame.pixels.dimensions(), (20, 10));
        assert_eq!(frame.pixels[(5, 5)].0, [255, 0, 0, 128]);
        assert_eq!(frame.pixels[(15, 5)].0, [0; 4]);
        assert!(frame.status.contains(" | SVG | "));
        false
    })
    .unwrap();
    assert!(seen);
    fs::write(
        &path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100000" height="100000"/>"#,
    )
    .unwrap();
    assert_eq!(full_preview(&path, |_| false), Err(TOO_LARGE.into()));
}

#[test]
fn svg_recognizes_embedded_rasters_with_or_without_compression() {
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    for ext in ["png", "jpg", "gif", "webp"] {
        let bytes = fs::read(fixture(&format!("color.{ext}"))).unwrap();
        let data: String = bytes.iter().map(|b| format!("%{b:02x}")).collect();
        let xml = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="128" height="96">
            <image width="128" height="96" href="data:image/{ext},{data}"/></svg>"#
        );
        let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
        gzip.write_all(xml.as_bytes()).unwrap();
        let compressed = gzip.finish().unwrap();
        for (file, content) in [
            ("a.svg", xml.as_bytes()),
            ("b.unknown", xml.as_bytes()),
            ("c.svgz", compressed.as_slice()),
        ] {
            let path = dir.path().join(file);
            fs::write(&path, content).unwrap();
            let pixels = thumbnail(&path, 128, 96).unwrap();
            assert_eq!(pixels[(64, 48)][3], 255, "{file} / {ext}");
        }
    }
}

#[test]
fn svgz_limits_decompressed_size() {
    use flate2::{Compression, write::GzEncoder};
    use std::io::{self, Read};
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    io::copy(&mut io::repeat(b' ').take(DOCUMENT_LIMIT + 1), &mut gzip).unwrap();
    let bytes = gzip.finish().unwrap();
    assert_eq!(svg::read(bytes.as_slice()), Err(TOO_LARGE.into()));
}

#[test]
fn png_and_webp_exif_controls_every_frame_and_thumbnail() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/orientation");
    for (name, corners) in [
        ("1.png", "RGBY"),
        ("2.webp", "GRYB"),
        ("3.png", "YBGR"),
        ("4.webp", "BYRG"),
        ("5prefix.webp", "RBGY"),
        ("6.png", "BRYG"),
        ("7.webp", "YGBR"),
        ("8anim.webp", "GYRB"),
    ] {
        let path = dir.join(name);
        let size = if name.as_bytes()[0] < b'5' {
            (120, 60)
        } else {
            (60, 120)
        };
        assert_eq!(dimensions(&path), Some(size), "{name}");
        let check = |image: &RgbaImage| {
            let (w, h) = image.dimensions();
            let mut colors = String::new();
            for (x, y) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                let [r, g, b, _] = image[(x * w / 4, y * h / 4)].0;
                colors.push(match (r > 200, g > 200, b > 200) {
                    (true, false, false) => 'R',
                    (false, true, false) => 'G',
                    (false, false, true) => 'B',
                    (true, true, false) => 'Y',
                    _ => '?',
                });
            }
            assert_eq!(colors, corners, "{name}");
        };
        check(&thumbnail(&path, 60, 60).unwrap());
        let mut frames = 0;
        full_preview(&path, |frame| {
            assert_eq!(frame.pixels.dimensions(), size);
            assert!(frame.status.contains("Acme A12"), "{name} {}", frame.status);
            check(&frame.pixels);
            frames += 1;
            frames < 2
        })
        .unwrap();
        assert_eq!(frames, if name == "8anim.webp" { 2 } else { 1 });
    }
}

#[test]
fn tiff_orientation_controls_size_corners_and_status() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/oriented.tiff");
    assert_eq!(dimensions(&path), Some((60, 120)));
    let small = thumbnail(&path, 60, 60).unwrap();
    assert_eq!(small.dimensions(), (30, 60));
    assert_eq!(small[(7, 15)].0, [0, 0, 255, 255]);
    let mut seen = false;
    full_preview(&path, |frame| {
        assert_eq!(frame.pixels.dimensions(), (60, 120));
        assert_eq!(frame.pixels[(45, 30)].0, [255, 0, 0, 255]);
        assert!(frame.status.contains(" | TIFF | 60x120 | "));
        assert!(!frame.status.contains("缩小"));
        seen = true;
        false
    })
    .unwrap();
    assert!(seen);
}

#[test]
fn direct_open_recognizes_cursor_and_bitmap_signatures_without_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("picture");
    let mut cursor = include_bytes!("../../../../tests/fixtures/first-layer.ico").to_vec();
    cursor[2] = 2;
    cursor[10..14].copy_from_slice(&[8, 0, 9, 0]);
    fs::write(&path, cursor).unwrap();
    assert_eq!(dimensions(&path), Some((16, 16)));
    assert_eq!(
        thumbnail(&path, 16, 16).unwrap()[(8, 8)].0,
        [255, 0, 0, 255]
    );
    fs::write(
        &path,
        b"#define mark_width 8\n#define mark_height 1\nstatic char mark_bits[] = { 0x01 };\n",
    )
    .unwrap();
    assert_eq!(dimensions(&path), Some((8, 1)));
    fs::write(
        &path,
        [0, 0, 0x81, 0, 1]
            .into_iter()
            .chain([0xff; 16])
            .collect::<Vec<u8>>(),
    )
    .unwrap();
    assert_eq!(dimensions(&path), Some((128, 1)));
    for data in [
        &[0, 0, 8, 1][..],
        &[0, 0, 8, 1, 255, 0],
        &[0, 0, 2, 0, 0, 0],
    ] {
        fs::write(&path, data).unwrap();
        assert_eq!(dimensions(&path), None);
    }
}

#[test]
fn portable_bitmaps_use_the_encoded_format_even_after_renaming() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.pgm");
    for (data, label) in [
        (&b"P1\n1 1\n0\n"[..], "PBM"),
        (b"P5\n1 1\n255\n\xff", "PGM"),
        (b"P6\n1 1\n255\n\xff\xff\xff", "PPM"),
    ] {
        fs::write(&path, data).unwrap();
        let mut status = None;
        full_preview(&path, |frame| {
            status = Some(frame.status);
            false
        })
        .unwrap();
        assert!(status.unwrap().contains(&format!(" | {label} | 1x1 | ")));
    }
}

#[test]
fn pdf_previews_only_the_rotated_first_page_with_or_without_extension() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = include_bytes!("../../../../tests/fixtures/two-pages.pdf");
    for name in ["pages.pdf", "pages.dat"] {
        let path = dir.path().join(name);
        fs::write(&path, pdf).unwrap();
        let mut pages = 0;
        full_preview(&path, |frame| {
            assert_eq!(frame.pixels.dimensions(), (60, 120));
            assert_eq!(frame.pixels[(15, 30)].0, [0, 0, 255, 255]);
            assert_eq!(frame.pixels[(59, 119)][3], 0);
            assert!(frame.status.contains(" | PDF | 60x120 | "));
            assert!(frame.delay.is_none());
            pages += 1;
            true
        })
        .unwrap();
        assert_eq!(pages, 1);
    }
}

#[test]
fn pdf_rejects_invalid_and_over_budget_documents() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invalid.pdf");
    let mut bytes = include_bytes!("../../../../tests/fixtures/two-pages.pdf").to_vec();
    let size = b"120.00 60.00";
    let start = bytes.windows(size.len()).position(|s| s == size).unwrap();
    for replacement in [b"100000 60.00", b"10000 10000 "] {
        bytes[start..start + size.len()].copy_from_slice(replacement);
        fs::write(&path, &bytes).unwrap();
        assert_eq!(full_preview(&path, |_| panic!()).unwrap_err(), TOO_LARGE);
    }
    fs::write(&path, b"%PDF-1.5\n%%EOF").unwrap();
    assert!(full_preview(&path, |_| panic!()).is_err());
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(DOCUMENT_LIMIT + 1)
        .unwrap();
    assert_eq!(full_preview(&path, |_| panic!()).unwrap_err(), TOO_LARGE);
}
