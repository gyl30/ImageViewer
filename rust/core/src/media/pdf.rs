use super::{CORRUPT, MAX_BYTES, RgbaImage, TOO_LARGE, read_document};
use hayro::{PixmapSettings, hayro_syntax::Pdf, vello_cpu::peniko::ImageAlphaType};
use std::io::Read;

pub(super) fn first_page(input: impl Read) -> Result<RgbaImage, String> {
    let pdf = Pdf::new(read_document(input)?).map_err(|_| CORRUPT)?;
    let page = pdf.pages().first().ok_or(CORRUPT)?;
    let (width, height) = page.render_dimensions();
    let (w, h) = (width.round() as u32, height.round() as u32);
    // hayro 将缩放后的尺寸截断为 u16，Qt 则按最接近的像素显示。
    if w.min(h) == 0 || w.max(h) > u16::MAX.into() || u64::from(w) * u64::from(h) > MAX_BYTES / 4 {
        return Err(TOO_LARGE.into());
    }
    let scale = |points: f32| {
        let ratio = points.round() / points;
        if points * ratio < points.round() {
            ratio.next_up()
        } else {
            ratio
        }
    };
    let settings = PixmapSettings {
        x_scale: scale(width),
        y_scale: scale(height),
        ..Default::default()
    };
    let pixels = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &settings,
    );
    RgbaImage::from_raw(w, h, pixels.take_rgba8(ImageAlphaType::Alpha))
        .ok_or_else(|| CORRUPT.into())
}
