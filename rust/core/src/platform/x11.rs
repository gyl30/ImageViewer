use x11rb::{
    connection::Connection,
    protocol::xproto::{
        ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt, CreateGCAux, Rectangle,
    },
    rust_connection::RustConnection,
};

pub fn wheel_buttons_only() -> bool {
    // winit 把滚动轴和滚轮按钮都映射成 LineDelta。存在滚动轴时保留每个增量。
    static BUTTONS_ONLY: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| detect_wheel_buttons().unwrap_or(false));
    *BUTTONS_ONLY
}

fn detect_wheel_buttons() -> Option<bool> {
    use x11rb::protocol::xinput::{ConnectionExt, Device, DeviceClassData, ScrollType};

    let (conn, _) = x11rb::connect(None).ok()?;
    let version = conn.xinput_xi_query_version(2, 1).ok()?.reply().ok()?;
    if (version.major_version, version.minor_version) < (2, 1) {
        return Some(true);
    }
    let devices = conn
        .xinput_xi_query_device(Device::ALL)
        .ok()?
        .reply()
        .ok()?;
    let vertical = devices.infos.iter().filter(|d| d.enabled).any(|device| {
        device.classes.iter().any(|class| {
            matches!(&class.data, DeviceClassData::Scroll(axis) if axis.scroll_type == ScrollType::VERTICAL)
        })
    });
    Some(!vertical)
}

pub fn depth(id: u32) -> Option<u8> {
    let (conn, _) = x11rb::connect(None).ok()?;
    Some(conn.get_geometry(id).ok()?.reply().ok()?.depth)
}

pub fn position(id: u32, scale: f32) -> Option<[f32; 2]> {
    let (conn, _) = x11rb::connect(None).ok()?;
    let root = conn.get_geometry(id).ok()?.reply().ok()?.root;
    let pos = conn
        .translate_coordinates(id, root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    Some([pos.dst_x as f32 / scale, pos.dst_y as f32 / scale])
}

pub fn move_to(id: u32, scale: f32, [x, y]: [f32; 2]) {
    if let Ok((conn, _)) = x11rb::connect(None) {
        let bounds = ConfigureWindowAux::new()
            .x((x * scale).round() as i32)
            .y((y * scale).round() as i32);
        if let Ok(request) = conn.configure_window(id, &bounds) {
            let _ = request.check();
        }
    }
}

pub fn window_id(window: &(impl raw_window_handle::HasWindowHandle + ?Sized)) -> Option<u32> {
    use raw_window_handle::RawWindowHandle;
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

pub struct HiddenCursor {
    conn: RustConnection,
    window: u32,
}

pub fn hide_cursor(window: u32) -> Option<Box<HiddenCursor>> {
    let (conn, _) = x11rb::connect(None).ok()?;
    let bitmap = conn.generate_id().ok()?;
    let gc = conn.generate_id().ok()?;
    let cursor = conn.generate_id().ok()?;
    // 位图的初始内容未定义，显式清零掩码，确保唯一的像素完全透明。
    conn.create_pixmap(1, bitmap, window, 1, 1).ok()?;
    conn.create_gc(gc, bitmap, &CreateGCAux::new().foreground(0))
        .ok()?;
    let pixel = Rectangle {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    conn.poly_fill_rectangle(bitmap, gc, &[pixel]).ok()?;
    conn.create_cursor(cursor, bitmap, bitmap, 0, 0, 0, 0, 0, 0, 0, 0)
        .ok()?;
    let attrs = ChangeWindowAttributesAux::new().cursor(cursor);
    conn.change_window_attributes(window, &attrs)
        .ok()?
        .check()
        .ok()?;
    Some(Box::new(HiddenCursor { conn, window }))
}

impl Drop for HiddenCursor {
    fn drop(&mut self) {
        let inherited = ChangeWindowAttributesAux::new().cursor(x11rb::NONE);
        if let Ok(request) = self.conn.change_window_attributes(self.window, &inherited) {
            let _ = request.check();
        }
    }
}

pub fn restore_outer_position(
    window: &(impl raw_window_handle::HasWindowHandle + ?Sized),
    scale: f32,
    [x, y]: [f32; 2],
) -> Option<()> {
    let id = window_id(window)?;
    let (conn, _) = x11rb::connect(None).ok()?;
    let tree = conn.query_tree(id).ok()?.reply().ok()?;
    if tree.parent == tree.root {
        return None;
    }
    let client = conn
        .translate_coordinates(id, tree.root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    let x = (x * scale).round() as i32;
    let y = (y * scale).round() as i32;
    // 部分窗口管理器把 winit 恢复的外框坐标用作客户区原点。
    if (i32::from(client.dst_x), i32::from(client.dst_y)) == (x, y) {
        let offset = conn.get_geometry(id).ok()?.reply().ok()?;
        if (offset.x, offset.y) != (0, 0) {
            let bounds = ConfigureWindowAux::new()
                .x(x + i32::from(offset.x))
                .y(y + i32::from(offset.y));
            conn.configure_window(id, &bounds).ok()?.check().ok()?;
        }
    }
    Some(())
}

/// 无合成器的 X11 桌面也能绘制不透明标题栏。仅请求移除系统装饰，保留移动和缩放。
pub fn set_frameless(id: u32) -> bool {
    use x11rb::{protocol::xproto::PropMode, wrapper::ConnectionExt as _};
    let Ok((conn, _)) = x11rb::connect(None) else {
        return false;
    };
    let Some(atom) = conn
        .intern_atom(false, b"_MOTIF_WM_HINTS")
        .ok()
        .and_then(|request| request.reply().ok())
        .map(|reply| reply.atom)
    else {
        return false;
    };
    const MWM_HINTS_DECORATIONS: u32 = 1 << 1;
    conn.change_property32(
        PropMode::REPLACE,
        id,
        atom,
        atom,
        &[MWM_HINTS_DECORATIONS, 0, 0, 0, 0],
    )
    .is_ok_and(|request| request.check().is_ok())
}
