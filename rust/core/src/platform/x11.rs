use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt};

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
