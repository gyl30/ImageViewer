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
