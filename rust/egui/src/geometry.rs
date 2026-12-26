use crate::platform::Geometry;
use eframe::egui;

pub trait WindowGeometry {
    fn builder(&self, default: [f32; 2]) -> egui::ViewportBuilder;
    fn record(&mut self, ctx: &egui::Context);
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

    fn record(&mut self, ctx: &egui::Context) {
        ctx.input(|input| {
            let v = input.viewport();
            if v.fullscreen == Some(true) || v.minimized == Some(true) {
                return;
            }
            self.maximized = v.maximized.unwrap_or_default();
            if !self.maximized
                && let Some(rect) = v.inner_rect
                && rect.is_positive()
            {
                self.size = Some(rect.size().into());
                self.position = v.outer_rect.map(|r| r.min.into());
            }
        });
    }
}
