use crate::platform::Geometry;
use eframe::egui;

pub trait WindowGeometry {
    fn builder(&self, default: [f32; 2]) -> egui::ViewportBuilder;
    fn record_window(&mut self, ctx: &egui::Context);
}

impl WindowGeometry for Geometry {
    fn builder(&self, default: [f32; 2]) -> egui::ViewportBuilder {
        let mut window = egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_inner_size(self.size.unwrap_or(default))
            .with_clamp_size_to_monitor_size(true)
            .with_maximized(self.maximized);
        if let Some(pos) = self.position {
            window = window.with_position(pos);
        }
        window
    }

    fn record_window(&mut self, ctx: &egui::Context) {
        ctx.input(|input| {
            let v = input.viewport();
            if v.minimized == Some(true) {
                return;
            }
            self.fullscreen = v.fullscreen.unwrap_or(self.fullscreen);
            if self.fullscreen {
                return;
            }
            if let Some(rect) = v.inner_rect {
                Geometry::record(
                    self,
                    rect.size().into(),
                    v.outer_rect.map(|r| r.min.into()),
                    v.maximized.unwrap_or_default(),
                );
            }
        });
    }
}
