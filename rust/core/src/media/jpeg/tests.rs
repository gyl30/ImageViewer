use super::*;
use crate::media::{fit, input};
use image::DynamicImage;
use std::sync::atomic::{AtomicUsize, Ordering};

fn spectral_thumbnail(
    decoder: &mut Decoder,
    size: (u32, u32),
    target: (u32, u32),
    stop: &(dyn Fn() -> bool + Sync),
) -> Option<RgbaImage> {
    row_thumbnail(decoder, size, target, crate::media::RowWindow::FULL, stop)
        .map(|image| image.pixels)
}

fn segment(data: &mut Vec<u8>, marker: u8, bytes: &[u8]) {
    data.extend([255, marker]);
    data.extend(((bytes.len() + 2) as u16).to_be_bytes());
    data.extend(bytes);
}

fn write_bits(data: &mut Vec<u8>, mut bits: Vec<u8>) {
    bits.resize(bits.len().next_multiple_of(8), 1);
    for group in bits.as_chunks::<8>().0 {
        let b = group.iter().fold(0, |acc, n| acc * 2 + n);
        data.push(b);
        if b == 255 {
            data.push(0);
        }
    }
}

fn spectral_image(sampling: usize) -> Vec<u8> {
    spectral_image_with_size(sampling, 33, 8193)
}

pub(in crate::media) fn spectral_image_with_size(sampling: usize, w: usize, h: usize) -> Vec<u8> {
    let mut data = vec![255, 216];
    let mut quant = [8; 65];
    quant[0] = 0;
    segment(&mut data, 0xdb, &quant);
    let mut frame = vec![8];
    frame.extend((h as u16).to_be_bytes());
    frame.extend((w as u16).to_be_bytes());
    frame.extend([3, 1, (0x11 * sampling) as u8, 0, 2, 0x11, 0, 3, 0x11, 0]);
    segment(&mut data, 0xc2, &frame);

    // DC 表用 0 表示一位差值。AC 表用 0 表示三位系数，10 表示块结束。
    let mut tables = vec![0, 1];
    tables.extend([0; 15]);
    tables.extend([1, 0x10, 1, 1, 1]);
    tables.extend([0; 13]);
    tables.extend([3, 0, 0x10]);
    segment(&mut data, 0xc4, &tables);
    segment(&mut data, 0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 0, 0]);
    let mcus = w.div_ceil(8 * sampling) * h.div_ceil(8 * sampling);
    let mut bits = Vec::new();
    for i in 0..mcus {
        for _ in 0..sampling * sampling + 2 {
            bits.extend([0, (i % 2) as u8]);
        }
    }
    write_bits(&mut data, bits);
    for (start, end) in [(1, 5), (6, 63)] {
        for channel in 1..=3 {
            segment(&mut data, 0xda, &[1, channel, 0, start, end, 0]);
            let blocks = if channel == 1 {
                w.div_ceil(8) * h.div_ceil(8)
            } else {
                mcus
            };
            // 高频色度每三个块共用一次结束码，让游程能跨过扫描恢复点。
            let mut bits = Vec::new();
            let run = if start == 6 && channel == 3 { 3 } else { 1 };
            for i in (0..blocks).step_by(run) {
                let sign = ((i + channel as usize) % 2) as u8;
                bits.extend([0, sign, 0, 1]);
                match (blocks - i).min(run) {
                    1 => bits.extend([1, 0]),
                    n => bits.extend([1, 1, 0, (n - 2) as u8]),
                }
            }
            write_bits(&mut data, bits);
        }
    }
    data.extend([255, 217]);
    data
}

#[test]
fn spectral_thumbnails_match_full_decode_with_padded_edges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bands.jpg");
    let size = (33, 8193);
    for sampling in [1, 2] {
        std::fs::write(&path, spectral_image(sampling)).unwrap();
        for width in [4, 8, 12, 16] {
            let target = (width, 8192);
            let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
            let actual = spectral_thumbnail(&mut decoder, size, target, &|| false);
            let full = decode(&mut decoder, size, target).unwrap();
            let expected = fit(DynamicImage::ImageRgba8(full), target).into_rgba8();
            let actual = actual.expect("应按行读取");
            assert_eq!(actual.dimensions(), expected.dimensions());
            assert!(actual == expected, "sampling={sampling}, width={width}");
        }
    }
}

#[test]
fn cancelling_mid_scan_keeps_the_input_readable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cancel.jpg");
    std::fs::write(&path, spectral_image(1)).unwrap();
    let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
    let calls = AtomicUsize::new(0);
    let stop = || calls.fetch_add(1, Ordering::Relaxed) >= 16;
    assert!(spectral_thumbnail(&mut decoder, (33, 8193), (8, 8192), &stop).is_none());
    assert!(calls.load(Ordering::Relaxed) > 16);
    assert!(decode(&mut decoder, (33, 8193), (8, 8192)).is_ok());
}

#[test]
fn unsupported_scan_layouts_and_incomplete_input_use_the_regular_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.jpg");
    let mut image = spectral_image(1);
    // 插入值为零的重启间隔，原解码器可以照常读取。
    image.splice(2..2, [255, 221, 0, 4, 0, 0]);
    std::fs::write(&path, &image).unwrap();
    let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
    assert!(spectral_thumbnail(&mut decoder, (33, 8193), (8, 8192), &|| false).is_none());
    assert!(decode(&mut decoder, (33, 8193), (8, 8192)).is_ok());
    image.drain(2..8);
    image.truncate(image.len() - 2);
    std::fs::write(&path, image).unwrap();
    let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
    assert!(spectral_thumbnail(&mut decoder, (33, 8193), (8, 8192), &|| false).is_none());
}

#[test]
fn gallery_bands_match_cropping_full_thumbnails() {
    use crate::media::RowWindow;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strip.jpg");
    let size = (33, 8193);
    let target = (8, 8192);
    for sampling in [0, 1, 2] {
        if sampling == 0 {
            image::RgbImage::from_fn(size.0, size.1, |x, y| {
                image::Rgb([(x * y) as u8, y as u8, (x ^ y) as u8])
            })
            .save(&path)
            .unwrap();
        } else {
            std::fs::write(&path, spectral_image(sampling)).unwrap();
        }
        let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
        let full = decode(&mut decoder, size, target).unwrap();
        let expected = fit(DynamicImage::ImageRgba8(full), target).into_rgba8();
        for visible in [0.0..0.05, 0.38..0.42, 0.95..1.0] {
            let window = RowWindow::around(&visible);
            let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
            let band =
                row_thumbnail(&mut decoder, size, target, window, &|| false).expect("应能按段读取");
            let range = window.rows(expected.height());
            assert_eq!(band.band.unwrap().first, range.start);
            assert_eq!(band.band.unwrap().full, expected.height());
            let crop = image::imageops::crop_imm(
                &expected,
                0,
                range.start,
                expected.width(),
                range.end - range.start,
            )
            .to_image();
            assert!(band.pixels == crop, "sampling={sampling}, rows={range:?}");
        }
    }
}

#[test]
fn prefetch_counts_padded_blocks_for_each_jpeg_component() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strip.jpg");
    for (sampling, blocks) in [(1, 5 * 1025 * 3), (2, 3 * 513 * 6)] {
        std::fs::write(&path, spectral_image(sampling)).unwrap();
        let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
        assert_eq!(coefficient_bytes(&mut decoder), Some(blocks * 136));
    }
    image::RgbImage::new(33, 8193).save(&path).unwrap();
    let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
    assert_eq!(coefficient_bytes(&mut decoder), Some(0));
}

#[test]
fn row_previews_match_the_decoder_at_both_resolutions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.jpg");
    for sampling in [1, 2] {
        std::fs::write(&path, spectral_image(sampling)).unwrap();
        for target in [PreviewTarget::Fit, PreviewTarget::Limit(u32::MAX)] {
            let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
            let actual = preview(&mut decoder, (33, 8193), target, &|| false);
            if target == PreviewTarget::Fit {
                decoder.set_options(decoder.options().jpeg_set_scale(JpegScale::Eighth));
            }
            let expected = decoder.decode().unwrap();
            let actual = actual.unwrap_or_else(|| {
                panic!("sampling={sampling}, fit={}", target == PreviewTarget::Fit)
            });
            assert!(actual.as_raw() == &expected);
        }
    }
}

#[test]
fn sequential_preview_reads_the_overview_and_the_last_partial_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sequential.jpg");
    let size = (33, 8193);
    let pixels = |x: u32, y: u32| image::Rgb([(x * y) as u8, y as u8, (x ^ y) as u8]);
    image::RgbImage::from_fn(size.0, size.1, pixels)
        .save(&path)
        .unwrap();
    check_sequential(&path, size);

    let size = (257u32, 8193u32);
    // 每排 MCU 复用一段独立编码的扫描数据，重启标记按 RST0 到 RST7 循环。
    image::RgbImage::from_fn(size.0, 8, pixels)
        .save(&path)
        .unwrap();
    let mut row = std::fs::read(&path).unwrap();
    let marker = |id| row.windows(2).position(|p| p == [255, id]).unwrap();
    let height = marker(0xc0) + 5;
    let scan = marker(0xda);
    row[height..height + 2].copy_from_slice(&(size.1 as u16).to_be_bytes());
    let mut data = row[..scan].to_vec();
    segment(&mut data, 0xdd, &(size.0.div_ceil(8) as u16).to_be_bytes());
    let start = scan + 2 + u16::from_be_bytes([row[scan + 2], row[scan + 3]]) as usize;
    data.extend(&row[scan..start]);
    for y in 0..size.1.div_ceil(8) {
        if y > 0 {
            data.extend([255, 0xd0 + ((y - 1) % 8) as u8]);
        }
        data.extend(&row[start..row.len() - 2]);
    }
    data.extend([255, 217]);
    std::fs::write(&path, &data).unwrap();
    check_sequential(&path, size);
    assert!(ScanIndex::current().is_none());

    // 第二段开头的重启序号正确，但上一段多了一字节，不能直接跳过。
    let split = data
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| (0xd0..=0xd7).contains(&pair[1]) && pair[0] == 255)
        .nth(256)
        .unwrap()
        .0;
    data.insert(split, 0);
    std::fs::write(&path, data).unwrap();
    let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
    assert!(preview(&mut decoder, size, PreviewTarget::Fit, &|| false).is_none());
}

fn check_sequential(path: &std::path::Path, size: (u32, u32)) {
    use crate::media::{Band, FileVersion};
    let decoder = || open(input::open(path, || false).unwrap()).unwrap();
    let mut reference = decoder();
    reference.set_options(reference.options().jpeg_set_scale(JpegScale::Eighth));
    let fit = preview(&mut decoder(), size, PreviewTarget::Fit, &|| false).unwrap();
    assert!(fit.as_raw() == &reference.decode().unwrap());
    let target = PreviewTarget::Rows {
        version: FileVersion::read(path).unwrap(),
        band: Band {
            first: size.1 - 19,
            end: size.1,
            full: size.1,
        },
    };
    let detail = preview(&mut decoder(), size, target, &|| false).unwrap();
    let full = decoder().decode().unwrap();
    assert!(detail.as_raw() == &full[((size.1 - 19) * size.0 * 4) as usize..]);
}

#[test]
fn indexed_detail_seeks_both_ways_and_detects_replaced_bytes() {
    use crate::media::{Band, FileVersion};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("indexed.jpg");
    let size = (33, 8193);
    let stride = size.0 as usize * 4;
    for sampling in [1, 2] {
        let mut bytes = spectral_image(sampling);
        std::fs::write(&path, &bytes).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let decoder = || open(input::open(&path, || false).unwrap()).unwrap();
        let detail = |first, end, stop: &(dyn Fn() -> bool + Sync)| {
            let band = Band {
                first,
                end,
                full: size.1,
            };
            preview(
                &mut decoder(),
                size,
                PreviewTarget::Rows { version, band },
                stop,
            )
        };
        preview(&mut decoder(), size, PreviewTarget::Fit, &|| false).unwrap();
        let expected = decoder().decode().unwrap();
        for (first, end) in [(8191, 8193), (4096, 4113), (4097, 4100), (1025, 1030)] {
            // 每排 MCU 都检查取消。预算允许从附近恢复，无法从头扫到图底。
            let polls = AtomicUsize::new(0);
            let actual =
                detail(first, end, &|| polls.fetch_add(1, Ordering::Relaxed) >= 80).unwrap();
            assert!(
                actual.as_raw() == &expected[first as usize * stride..end as usize * stride],
                "sampling={sampling} rows={first}..{end}"
            );
        }

        // 同尺寸、同长度，首个 DC 差值反号会改变后续所有预测值。
        let scan = bytes
            .windows(2)
            .position(|pair| pair == [255, 218])
            .unwrap();
        bytes[scan + 14] ^= 0x40;
        std::fs::write(&path, &bytes).unwrap();
        let changed = decoder().decode().unwrap();
        assert_ne!(changed[8192 * stride..], expected[8192 * stride..]);
        assert_eq!(
            detail(8192, 8193, &|| false).unwrap().as_raw(),
            &changed[8192 * stride..]
        );
    }
}

#[test]
fn subsampled_detail_matches_full_decode_across_mcu_boundaries() {
    use crate::media::{Band, FileVersion};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("420.jpg");
    for (width, height) in [(32, 8192), (33, 8193), (47, 8212)] {
        std::fs::write(&path, spectral_image_with_size(2, width, height)).unwrap();
        let version = FileVersion::read(&path).unwrap();
        let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
        let expected = decoder.decode().unwrap();
        let full = height as u32;
        for rows in [
            0..1,
            15..16,
            16..17,
            4095..4113,
            full - 19..full,
            full - 1..full,
        ] {
            let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
            let target = PreviewTarget::Rows {
                version,
                band: Band {
                    first: rows.start,
                    end: rows.end,
                    full,
                },
            };
            let actual = preview(&mut decoder, (width as u32, full), target, &|| false).unwrap();
            let bytes = rows.start as usize * width * 4..rows.end as usize * width * 4;
            assert!(
                actual.as_raw() == &expected[bytes],
                "{width}×{height} rows={rows:?}"
            );
        }
    }
}

#[test]
fn detail_rows_match_full_pixels_and_reject_stale_geometry() {
    use crate::media::{Band, FileVersion, FrameExtent, preview_versioned};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("detail.jpg");
    let size = (33, 8193);
    std::fs::write(&path, spectral_image(1)).unwrap();
    let version = FileVersion::read(&path).unwrap();
    let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
    let expected = decoder.decode().unwrap();
    let request = |first, end, full| PreviewTarget::Rows {
        version,
        band: Band { first, end, full },
    };
    for (first, end) in [(4095, 4547), (8192, 8193), (0, 1), (77, 77), (8120, 8194)] {
        let mut decoder = open(input::open(&path, || false).unwrap()).unwrap();
        let rows = preview(&mut decoder, size, request(first, end, size.1), &|| false);
        if first >= end || end > size.1 {
            assert!(rows.is_none());
        } else {
            let stride = size.0 as usize * 4;
            assert!(
                rows.unwrap().as_raw() == &expected[first as usize * stride..end as usize * stride]
            );
        }
    }
    // 尺寸和采样保持不变，仅更改文件版本，旧请求也不能复用新文件的行。
    let mut changed = spectral_image(1);
    changed.splice(2..2, [255, 254, 0, 2]);
    std::fs::write(&path, changed).unwrap();
    let mut received = None;
    preview_versioned(
        &path,
        request(4095, 4547, size.1),
        Some(version),
        || false,
        |_, frame| {
            received = Some(frame);
            false
        },
    )
    .unwrap();
    let frame = received.unwrap();
    assert!(matches!(frame.extent, FrameExtent::Full));
    assert_eq!(frame.pixels.dimensions(), size);
}

#[test]
fn fitted_preview_keeps_source_geometry_and_upgrades_on_zoom() {
    use crate::{
        platform::Settings,
        viewer::{Action, Viewer},
    };
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.jpg");
    std::fs::write(&path, spectral_image(1)).unwrap();
    let mut viewer = Viewer::with_settings(Settings::default(), None).unwrap();
    viewer.dispatch(Action::Open(path));
    let wait = |viewer: &mut Viewer, height| {
        let start = Instant::now();
        loop {
            viewer.tick(false);
            if let Some(card) = viewer.preview(500., 500.) {
                let image = card.image.unwrap();
                if image.pixels.height() == height {
                    return image;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let overview = wait(&mut viewer, 1025);
    assert_eq!(overview.pixels.width(), 5);
    assert!(viewer.title(true).contains("33x8193"));
    assert!(viewer.status(true).contains("33x8193"));
    viewer.dispatch(Action::RotateRight);
    let rotated = viewer.preview(500., 500.).unwrap().image.unwrap();
    assert_eq!(rotated.pixels.dimensions(), (1025, 5));
    viewer.dispatch(Action::Original);
    let pending = viewer.preview(500., 500.).unwrap();
    assert!(pending.w <= 8192. && pending.h <= 8192.);
    let full = wait(&mut viewer, 33);
    assert!(full.still);
    assert!(full.pixels.width() >= 500);
    assert_ne!(overview.id, full.id);
    viewer.dispatch(Action::Pan(-2000., 0.));
    let moved = wait(&mut viewer, 33);
    assert!(moved.still);
    assert_ne!(moved.id, full.id);
    viewer.dispatch(Action::Fit);
    let fit = wait(&mut viewer, 5);
    assert_eq!(fit.id, rotated.id);
    viewer.dispatch(Action::RotateLeft);
    let restored = wait(&mut viewer, 1025);
    assert!(restored.pixels == overview.pixels);
    viewer.dispatch(Action::Original);
    viewer.dispatch(Action::Zoom(32.));
    for _ in 0..4 {
        let card = viewer.preview(500., 500.).unwrap();
        assert!(card.w <= 8192. && card.h <= 8192.);
        assert!(card.x <= 0. && card.y <= 0.);
        assert!(card.x + card.w >= 500. && card.y + card.h >= 500.);
        viewer.dispatch(Action::RotateRight);
    }
    assert!(viewer.title(true).contains("33x8193"));
}

#[test]
fn parallel_fit_checks_all_bands_and_indexes_the_last_partial_row() {
    use crate::media::{Band, FileVersion};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tall.jpg");
    let size = (513, 16385);
    let mut bytes = spectral_image_with_size(1, size.0 as usize, size.1 as usize);
    std::fs::write(&path, &bytes).unwrap();
    let decoder = || open(input::open(&path, || false).unwrap()).unwrap();
    let mut reference = decoder();
    reference.set_options(reference.options().jpeg_set_scale(JpegScale::Eighth));
    let fit = preview(&mut decoder(), size, PreviewTarget::Fit, &|| false).unwrap();
    assert!(fit.as_raw() == &reference.decode().unwrap());

    let band = Band {
        first: size.1 - 19,
        end: size.1,
        full: size.1,
    };
    let target = PreviewTarget::Rows {
        version: FileVersion::read(&path).unwrap(),
        band,
    };
    let polls = AtomicUsize::new(0);
    let rows = preview(&mut decoder(), size, target, &|| {
        polls.fetch_add(1, Ordering::Relaxed) >= 80
    })
    .unwrap();
    let original = decoder().decode().unwrap();
    assert!(rows.as_raw() == &original[(band.first * size.0 * 4) as usize..]);

    let polls = AtomicUsize::new(0);
    assert!(
        preview(&mut decoder(), size, PreviewTarget::Fit, &|| polls
            .fetch_add(1, Ordering::Relaxed)
            >= 16)
        .is_none()
    );
    bytes.drain(bytes.len() - 6..bytes.len() - 2);
    std::fs::write(&path, bytes).unwrap();
    assert!(preview(&mut decoder(), size, PreviewTarget::Fit, &|| false).is_none());
}
