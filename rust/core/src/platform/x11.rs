use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt};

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
    let offset = conn.get_geometry(id).ok()?.reply().ok()?;
    let current = (i32::from(client.dst_x), i32::from(client.dst_y));
    // 无边框窗口进入全屏时，窗口管理器可能还未完成首次定位。
    // 有边框时只修正把外框坐标当作客户区原点的情况。
    let target = if (offset.x, offset.y) == (0, 0) && current != (x, y) {
        // 显示器布局可能已改变，不把窗口移出当前桌面。
        let root = conn.get_geometry(tree.root).ok()?.reply().ok()?;
        if x >= i32::from(root.width)
            || y >= i32::from(root.height)
            || x + i32::from(offset.width) <= 0
            || y + i32::from(offset.height) <= 0
        {
            return None;
        }
        (x, y)
    } else if current == (x, y) {
        (x + i32::from(offset.x), y + i32::from(offset.y))
    } else {
        return Some(());
    };
    if target != current {
        let bounds = ConfigureWindowAux::new().x(target.0).y(target.1);
        conn.configure_window(id, &bounds).ok()?.check().ok()?;
    }
    Some(())
}
