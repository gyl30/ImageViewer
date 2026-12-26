//! 所有 Rust 窗口共用的内置矢量资源。
use resvg::{tiny_skia, usvg};

pub const RESTORE: &[u8] = include_bytes!("../../../icons/restore.svg");
pub const MAXIMIZE: &[u8] = include_bytes!("../../../icons/maximize.svg");
pub const MINIMIZE: &[u8] = include_bytes!("../../../icons/minimize.svg");
pub const CLOSE: &[u8] = include_bytes!("../../../icons/close.svg");

pub const HELP: &[u8] = include_bytes!("../../../icons/help.svg");
pub const GRID: &[u8] = include_bytes!("../../../icons/grid.svg");
pub const THEME: &[u8] = include_bytes!("../../../icons/theme.svg");
pub const SUN: &[u8] = include_bytes!("../../../icons/sun.svg");
pub const PREVIOUS: &[u8] = include_bytes!("../../../icons/previous.svg");
pub const NEXT: &[u8] = include_bytes!("../../../icons/next.svg");
pub const FIT: &[u8] = include_bytes!("../../../icons/fit.svg");
pub const ACTUAL_SIZE: &[u8] = include_bytes!("../../../icons/actual-size.svg");
pub const FIT_WIDTH: &[u8] = include_bytes!("../../../icons/fit-width.svg");
pub const ZOOM_IN: &[u8] = include_bytes!("../../../icons/zoom-in.svg");
pub const ZOOM_OUT: &[u8] = include_bytes!("../../../icons/zoom-out.svg");
pub const ROTATE_RIGHT: &[u8] = include_bytes!("../../../icons/rotate-right.svg");
pub const PLAY: &[u8] = include_bytes!("../../../icons/play.svg");
pub const PAUSE: &[u8] = include_bytes!("../../../icons/pause.svg");
pub const MORE: &[u8] = include_bytes!("../../../icons/more.svg");
pub const IMAGE: &[u8] = include_bytes!("../../../icons/image.svg");

pub fn raster(bytes: &[u8], size: u32) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).expect("内置 SVG");
    let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
}

/// 以三倍分辨率绘制 20px 图标。返回非预乘 RGBA，供不同后端上传纹理。
pub const SIZE: u32 = 60;

fn rgba(svg: &'static [u8], dark: bool) -> Vec<u8> {
    let p = crate::theme::Palette::new(dark);
    let [_, r, g, b] = if svg == IMAGE { p.muted } else { p.text }.to_be_bytes();
    raster(svg, SIZE)
        .pixels()
        .iter()
        .flat_map(|p| [r, g, b, p.alpha()])
        .collect()
}

/// 每种主题、每个内置图标在对应后端只上传一次。
pub struct Cache<T>(std::cell::RefCell<std::collections::HashMap<(&'static [u8], bool), T>>);

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self(Default::default())
    }
}

impl<T: Clone> Cache<T> {
    pub fn get(&self, svg: &'static [u8], dark: bool, upload: impl FnOnce(Vec<u8>) -> T) -> T {
        self.0
            .borrow_mut()
            .entry((svg, dark))
            .or_insert_with(|| upload(rgba(svg, dark)))
            .clone()
    }
}
