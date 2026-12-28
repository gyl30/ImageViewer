use gtk4::{ApplicationWindow, prelude::*};
use imageviewer_core::platform::Geometry;

pub fn present(window: &ApplicationWindow, saved: Geometry, preview: bool) {
    let [w, h] = saved.size.unwrap_or(if preview {
        [1200., 800.]
    } else {
        [1024., 768.]
    });
    window.set_default_size(w as i32, h as i32);
    if saved.maximized {
        window.maximize();
    }
    window.present();
    #[cfg(target_os = "linux")]
    if let Some(pos) = saved.position
        && !saved.maximized
        && let Some((id, scale)) = x11_surface(window)
    {
        imageviewer_core::platform::x11::move_to(id, scale, pos);
    }
}

pub fn record(window: &ApplicationWindow, saved: &mut Geometry) {
    if !window.is_visible() || window.is_fullscreen() {
        return;
    }
    #[cfg(target_os = "linux")]
    let position = x11_surface(window)
        .and_then(|(id, scale)| imageviewer_core::platform::x11::position(id, scale));
    #[cfg(not(target_os = "linux"))]
    let position = None;
    saved.record(
        [
            window.allocated_width() as f32,
            window.allocated_height() as f32,
        ],
        position,
        window.is_maximized(),
    );
}

#[cfg(target_os = "linux")]
fn x11_surface(window: &ApplicationWindow) -> Option<(u32, f32)> {
    let surface = window.surface()?.downcast::<gdk4_x11::X11Surface>().ok()?;
    Some((
        surface.xid().try_into().ok()?,
        surface.scale_factor() as f32,
    ))
}
