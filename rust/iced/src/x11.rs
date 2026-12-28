use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xinput::{self, ConnectionExt},
    },
    rust_connection::RustConnection,
};

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub id: u32,
    pub scale: f32,
}

impl Frame {
    // 切换全屏时 winit 的移动事件可能使用变化前的边框偏移。
    pub fn outer_position(self) -> Option<[f32; 2]> {
        use x11rb::protocol::xproto::ConnectionExt;

        let (conn, _) = x11rb::connect(None).ok()?;
        let tree = conn.query_tree(self.id).ok()?.reply().ok()?;
        if tree.parent == tree.root {
            return None;
        }
        let outer = tree.parent;
        let pos = conn
            .translate_coordinates(outer, tree.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some([pos.dst_x as f32 / self.scale, pos.dst_y as f32 / self.scale])
    }
}

pub struct Pinch {
    connection: RustConnection,
    gesture: Gesture,
}

impl Pinch {
    pub fn listen(window: u32) -> Option<Self> {
        let (connection, _) = x11rb::connect(None).ok()?;
        let version = connection
            .xinput_xi_query_version(2, 4)
            .ok()?
            .reply()
            .ok()?;
        if (version.major_version, version.minor_version) < (2, 4) {
            return None;
        }
        let events = (1_u32 << xinput::GESTURE_PINCH_BEGIN_EVENT)
            | (1 << xinput::GESTURE_PINCH_UPDATE_EVENT)
            | (1 << xinput::GESTURE_PINCH_END_EVENT);
        let mask = xinput::EventMask {
            deviceid: xinput::Device::ALL_MASTER.into(),
            mask: vec![xinput::XIEventMask::from(events)],
        };
        connection
            .xinput_xi_select_events(window, &[mask])
            .ok()?
            .check()
            .ok()?;
        Some(Self {
            connection,
            gesture: Gesture::default(),
        })
    }

    pub fn poll(&mut self) -> Option<f32> {
        let mut factor = 1.;
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            factor *= self.gesture.update(event);
        }
        (factor != 1.).then_some(factor)
    }
}

#[derive(Default)]
struct Gesture(Option<(u16, f32)>);

impl Gesture {
    fn update(&mut self, event: Event) -> f32 {
        match event {
            Event::XinputGesturePinchBegin(e) => self.0 = Some((e.sourceid, 1.)),
            Event::XinputGesturePinchUpdate(e) => {
                if let Some((source, scale)) = &mut self.0
                    && *source == e.sourceid
                    && e.scale > 0
                {
                    // XI 2.4 的 16.16 比例以手势起点为基准。
                    let next = e.scale as f32 / 65536.;
                    return next / std::mem::replace(scale, next);
                }
            }
            Event::XinputGesturePinchEnd(e)
                if self.0.is_some_and(|(source, _)| source == e.sourceid) =>
            {
                self.0 = None
            }
            _ => {}
        }
        1.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_scales_do_not_compound_or_survive_a_cancelled_pinch() {
        let mut gesture = Gesture::default();
        let update = |scale| {
            Event::XinputGesturePinchUpdate(xinput::GesturePinchUpdateEvent {
                scale,
                ..Default::default()
            })
        };
        gesture.update(Event::XinputGesturePinchBegin(Default::default()));
        assert_eq!(gesture.update(update(98304)), 1.5);
        assert_eq!(gesture.update(update(98304)), 1.);
        assert_eq!(gesture.update(update(49152)), 0.5);
        gesture.update(Event::XinputGesturePinchEnd(Default::default()));
        assert_eq!(gesture.update(update(131072)), 1.);
    }

    #[test]
    #[ignore = "需要 XInput 2.4 虚拟显示器"]
    fn subscribes_only_on_the_preview_window() {
        use x11rb::protocol::xproto::{ConnectionExt, WindowClass};
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let id = conn.generate_id().unwrap();
        conn.create_window(
            0,
            id,
            root,
            0,
            0,
            160,
            120,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &Default::default(),
        )
        .unwrap()
        .check()
        .unwrap();
        let pinch = Pinch::listen(id).unwrap();
        let events = |window| {
            pinch
                .connection
                .xinput_xi_get_selected_events(window)
                .unwrap()
                .reply()
                .unwrap()
                .masks
        };
        assert!(events(root).is_empty());
        let selected = events(id);
        for kind in [
            xinput::GESTURE_PINCH_BEGIN_EVENT,
            xinput::GESTURE_PINCH_UPDATE_EVENT,
            xinput::GESTURE_PINCH_END_EVENT,
        ] {
            assert!(u32::from(selected[0].mask[0]) & (1 << kind) != 0);
        }
    }
}
