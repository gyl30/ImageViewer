use image::{ImageFormat, Rgb, RgbImage};
use imageviewer_core::media;
use proptest::prelude::*;

proptest! {
    #[test]
    fn gallery_and_preview_agree_on_generated_photos(
        format in prop::sample::select(vec![
            ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::Bmp,
            ImageFormat::Gif, ImageFormat::WebP, ImageFormat::Tiff, ImageFormat::Ico, ImageFormat::Pnm,
        ]),
        (width, height) in (1u32..=64, 1u32..=64),
        side in 1u32..=64,
        (max_width, max_height) in (1u32..=96, 1u32..=96),
        colors in any::<[[u8; 3]; 2]>(),
        stem in "[a-zA-Z0-9%&,中_ ]{1,20}",
    ) {
        let dir = tempfile::tempdir()?;
        let filename = format!("照片 %1{stem}.{}", format.extensions_str()[0]);
        let path = dir.path().join(&filename);
        // 两种不透明颜色也能由 GIF 调色板无损表达。
        let source = RgbImage::from_fn(width, height, |x, y| {
            Rgb(colors[((x + y) % 2) as usize])
        });
        source.save_with_format(&path, format)?;
        prop_assert_eq!(media::dimensions(&path), Some((width, height)));

        let thumb = media::thumbnail(&path, max_width, max_height)
            .ok_or_else(|| TestCaseError::fail("有效图片没有缩略图"))?;
        prop_assert!((1..=max_width.min(width)).contains(&thumb.width()));
        prop_assert!((1..=max_height.min(height)).contains(&thumb.height()));

        let mut frames = Vec::new();
        media::preview(&path, width.max(height), |frame| {
            frames.push(frame);
            frames.len() < 2
        }).map_err(TestCaseError::fail)?;
        prop_assert_eq!(frames.len(), 1);
        let frame = frames.pop().unwrap();
        prop_assert!(frame.status.starts_with(&filename));
        prop_assert!(frame.delay.is_none());
        prop_assert_eq!(frame.pixels.dimensions(), (width, height));
        prop_assert!(frame.pixels.pixels().all(|p| p[3] == 255));
        if format != ImageFormat::Jpeg {
            prop_assert!(frame.pixels.pixels().zip(source.pixels()).all(|(p, q)| p.0[..3] == q.0));
        }
        if width <= max_width && height <= max_height {
            prop_assert_eq!(&thumb, &frame.pixels);
        } else if format == ImageFormat::Png {
            let reference = image::DynamicImage::ImageRgba8(frame.pixels);
            prop_assert_eq!(thumb, reference.thumbnail(max_width, max_height).into_rgba8());
        }

        // 限制预览长边后检查真实输出，不能只验证原尺寸解码。
        let mut scaled = None;
        media::preview(&path, side, |f| {
            scaled = Some(f);
            false
        }).map_err(TestCaseError::fail)?;
        let scaled = scaled.ok_or_else(|| TestCaseError::fail("没有预览帧"))?;
        let (w, h) = scaled.pixels.dimensions();
        prop_assert_eq!(w.max(h), side.min(width.max(height)));
        prop_assert!((1..=width).contains(&w) && (1..=height).contains(&h));
        prop_assert_eq!(scaled.status.contains(" | 原图 "), side < width.max(height));
        prop_assert_eq!(media::thumbnail(&path, side, side), Some(scaled.pixels));
    }
}
