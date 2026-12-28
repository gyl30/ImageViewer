//! 快捷键面板与父窗口使用同一套逻辑像素坐标。仅在用户拖动时记录位置。
#[derive(Clone, Copy, Debug, Default)]
pub struct Panel(Option<Bounds>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 每一轴的 -1、0、1 分别表示拖动起始边、保持不变、拖动结束边。
pub type Edge = [i8; 2];
const INSET: f32 = 12.;

impl Panel {
    pub fn bounds(self, [w, h]: [f32; 2]) -> Bounds {
        let fit = |limit: f32, default: f32, saved: Option<(f32, f32)>| {
            let inset = INSET.min(limit * 0.5);
            let length = saved.map_or(default, |(_, n)| n).min(limit - 2. * inset);
            let start = saved.map_or_else(|| ((limit - length) / 2.).floor(), |(p, _)| p);
            (
                start.clamp(inset, (limit - inset - length).max(inset)),
                length,
            )
        };
        let (x, width) = fit(w, 520., self.0.map(|b| (b.x, b.width)));
        let (y, height) = fit(h, 716., self.0.map(|b| (b.y, b.height)));
        Bounds {
            x,
            y,
            width,
            height,
        }
    }
}

impl Bounds {
    /// 拖动时固定对边。父窗口小于最小尺寸时，优先保证整个面板可见。
    pub fn resize(self, edge: Edge, delta: [f32; 2], window: [f32; 2]) -> Panel {
        let b = Panel(Some(self)).bounds(window);
        let axis = |i: usize, p: f32, len: f32, minimum: f32| {
            let minimum = minimum.min(len);
            match edge[i] {
                -1 => {
                    let d = delta[i].clamp((INSET - p).min(0.), len - minimum);
                    (p + d, len - d)
                }
                1 => (
                    p,
                    (len + delta[i]).clamp(minimum, (window[i] - INSET - p).max(minimum)),
                ),
                _ => (p, len),
            }
        };
        let (x, width) = axis(0, b.x, b.width, 320.);
        let (y, height) = axis(1, b.y, b.height, 200.);
        Panel(Some(Self {
            x,
            y,
            width,
            height,
        }))
    }

    /// 边缘命中区域横跨边框，角部加宽，避免覆盖关闭按钮和滚动条。
    pub fn zones(self) -> impl Iterator<Item = (Edge, Self)> {
        let axis = |side, p: f32, length: f32| match side {
            -1 => (p - 4., 10.),
            1 => (p + length - 6., 10.),
            _ => (p + 6., (length - 12_f32).max(0.)),
        };
        [
            [-1, 0],
            [1, 0],
            [0, -1],
            [0, 1],
            [-1, -1],
            [1, -1],
            [-1, 1],
            [1, 1],
        ]
        .into_iter()
        .map(move |edge| {
            let (x, width) = axis(edge[0], self.x, self.width);
            let (y, height) = axis(edge[1], self.y, self.height);
            (
                edge,
                Self {
                    x,
                    y,
                    width,
                    height,
                },
            )
        })
    }

    pub fn hit(self, x: f32, y: f32) -> Option<Edge> {
        self.zones()
            .find(|(_, b)| x >= b.x && x < b.x + b.width && y >= b.y && y < b.y + b.height)
            .map(|(edge, _)| edge)
    }
}

#[test]
fn resize_preserves_opposite_edges_and_stays_inside_parent() {
    for w in [180., 440., 900., 1600.] {
        for h in [120., 320., 800., 1024.] {
            let window = [w, h];
            let b = Panel::default().bounds(window);
            assert_eq!(b.hit(w / 2., h / 2.), None);
            for (edge, z) in b.zones() {
                assert_eq!(b.hit(z.x + z.width / 2., z.y + z.height / 2.), Some(edge));
                for delta in [-1000., -20., 0., 80., 1000.] {
                    let panel = b.resize(edge, [delta, -delta], window);
                    let r = panel.bounds(window);
                    assert!(r.x >= INSET && r.x + r.width <= w - INSET);
                    assert!(r.y >= INSET && r.y + r.height <= h - INSET);
                    assert!(r.width >= 320_f32.min(w - 24.) && r.height >= 200_f32.min(h - 24.));
                    if edge[0] >= 0 {
                        assert_eq!(r.x, b.x);
                    }
                    if edge[0] <= 0 {
                        assert_eq!(r.x + r.width, b.x + b.width);
                    }
                    if edge[1] >= 0 {
                        assert_eq!(r.y, b.y);
                    }
                    if edge[1] <= 0 {
                        assert_eq!(r.y + r.height, b.y + b.height);
                    }
                    let shrunk = panel.bounds([400., 300.]);
                    assert!(shrunk.x + shrunk.width <= 388. && shrunk.y + shrunk.height <= 288.);
                }
            }
        }
    }
}
