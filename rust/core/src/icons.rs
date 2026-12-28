//! 所有 Rust 窗口共用的内置矢量资源。
use crate::theme::Theme;
use resvg::{tiny_skia, usvg};

pub const RESTORE: &[u8] = include_bytes!("../../../icons/restore.svg");
pub const MAXIMIZE: &[u8] = include_bytes!("../../../icons/maximize.svg");
pub const MINIMIZE: &[u8] = include_bytes!("../../../icons/minimize.svg");
pub const CLOSE: &[u8] = include_bytes!("../../../icons/close.svg");

pub const COPY_PATH: &[u8] = include_bytes!("../../../icons/copy-path.svg");
pub const OPEN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2 19V5h7l2 2h9v3M2 19l4-9h16l-4 9H2Z"/></svg>"#;
pub const FOLDER: &[u8] = include_bytes!("../../../icons/folder.svg");
pub const FULLSCREEN: &[u8] = include_bytes!("../../../icons/fullscreen.svg");
pub const EXIT_FULLSCREEN: &[u8] = include_bytes!("../../../icons/exit-fullscreen.svg");
pub const ROTATE_LEFT: &[u8] = include_bytes!("../../../icons/rotate-left.svg");
pub const GRID: &[u8] = include_bytes!("../../../icons/grid.svg");
pub const PREVIOUS: &[u8] = include_bytes!("../../../icons/previous.svg");
pub const NEXT: &[u8] = include_bytes!("../../../icons/next.svg");
pub const FIT: &[u8] = include_bytes!("../../../icons/fit.svg");
pub const FIT_WIDTH: &[u8] = include_bytes!("../../../icons/fit-width.svg");
pub const ZOOM_IN: &[u8] = include_bytes!("../../../icons/zoom-in.svg");
pub const ZOOM_OUT: &[u8] = include_bytes!("../../../icons/zoom-out.svg");
pub const ROTATE_RIGHT: &[u8] = include_bytes!("../../../icons/rotate-right.svg");
pub const PLAY: &[u8] = include_bytes!("../../../icons/play.svg");
pub const PAUSE: &[u8] = include_bytes!("../../../icons/pause.svg");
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

// 经典窗口的圆形按钮在 Qt 中由样式表绘制。这里按同一组色标生成矢量资源。
macro_rules! traffic_light {
    ($light:literal, $middle:literal, $dark:literal, $edge:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><defs><radialGradient id="a" cx=".5" cy=".75" r=".75" fx=".5" fy=".85">"#,
            r#"<stop stop-color='"#, $light, r#"'/><stop offset=".55" stop-color='"#, $middle, r#"'/><stop offset="1" stop-color='"#, $dark,
            r#"'/></radialGradient></defs><circle cx="7" cy="7" r="6.5" fill="url(#a)" stroke='"#, $edge, r#"'/></svg>"#
        ).as_bytes()
    };
}

pub fn themed(svg: &'static [u8], theme: Theme) -> &'static [u8] {
    match (theme, svg) {
        (Theme::Mac, CLOSE) => traffic_light!("#FFB3A6", "#EE5B4E", "#C2281E", "#8C2A22"),
        (Theme::Mac, MINIMIZE) => traffic_light!("#FFE9A3", "#F7B93C", "#D08A12", "#94661A"),
        (Theme::Mac, MAXIMIZE | RESTORE) => {
            traffic_light!("#CDF5B0", "#7CC853", "#47962B", "#3E7429")
        }
        (Theme::Mac, PLAY) => include_bytes!("../../../icons/mac/play.svg"),
        (Theme::Mac, PAUSE) => include_bytes!("../../../icons/mac/pause.svg"),
        (Theme::Xp, PLAY) => include_bytes!("../../../icons/xp/play.svg"),
        (Theme::Xp, PAUSE) => include_bytes!("../../../icons/xp/pause.svg"),
        (Theme::Xp, CLOSE) => include_bytes!("../../../icons/xp/close.svg"),
        (Theme::Xp, MAXIMIZE) => include_bytes!("../../../icons/xp/maximize.svg"),
        (Theme::Xp, MINIMIZE) => include_bytes!("../../../icons/xp/minimize.svg"),
        _ => svg,
    }
}

pub fn rgba(svg: &'static [u8], theme: Theme) -> Vec<u8> {
    let source = themed(svg, theme);
    let bitmap = raster(source, SIZE);
    if theme == Theme::Mac && source != svg {
        return bitmap
            .pixels()
            .iter()
            .flat_map(|p| {
                let pixel = p.demultiply();
                [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
            })
            .collect();
    }
    let color = match (theme, svg) {
        (_, IMAGE) => theme.palette().muted,
        (Theme::Xp, _) => 0xffffff,
        (Theme::Mac, _) => 0x333333,
        _ => theme.palette().text,
    };
    let [_, r, g, b] = color.to_be_bytes();
    bitmap
        .pixels()
        .iter()
        .flat_map(|p| [r, g, b, p.alpha()])
        .collect()
}

/// 每种主题、每个内置图标在对应后端只上传一次。
pub struct Cache<T>(std::cell::RefCell<std::collections::HashMap<(&'static [u8], Theme), T>>);

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self(Default::default())
    }
}

impl<T: Clone> Cache<T> {
    pub fn get(&self, svg: &'static [u8], theme: Theme, upload: impl FnOnce(Vec<u8>) -> T) -> T {
        self.0
            .borrow_mut()
            .entry((svg, theme))
            .or_insert_with(|| upload(rgba(svg, theme)))
            .clone()
    }
}
