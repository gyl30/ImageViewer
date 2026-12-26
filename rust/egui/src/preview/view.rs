use eframe::egui::{Color32, Mesh, Rect, TextureId, Vec2, epaint::Vertex};
pub use imageviewer_core::view::{Change, Mode, View};
pub trait MeshView {
    fn mesh(&mut self, texture: TextureId, area: Rect, size: Vec2) -> Mesh;
}
impl MeshView for View {
    fn mesh(&mut self, texture: TextureId, area: Rect, size: Vec2) -> Mesh {
        let rect = self.bounds(area, size);
        let mut mesh = Mesh::with_texture(texture);
        let positions = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ];
        mesh.vertices.extend(
            positions
                .into_iter()
                .zip(self.uv())
                .map(|(pos, uv)| Vertex {
                    pos,
                    uv,
                    color: Color32::WHITE,
                }),
        );
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, pos2, vec2};

    #[test]
    fn flip_after_rotation_follows_screen_axes() {
        let mut view = View::default();
        let mut mode = Mode::Fit;
        let size = vec2(60., 40.);
        view.change(Change::Right, &mut mode, 1., Vec2::ZERO);
        view.change(Change::Horizontal, &mut mode, 1., Vec2::ZERO);
        assert_eq!(view.size(size), vec2(40., 60.));
        let mesh = view.mesh(
            TextureId::default(),
            Rect::from_min_size(Pos2::ZERO, size),
            view.size(size),
        );
        for v in mesh.vertices {
            assert_eq!(v.uv, pos2((v.pos.y + 10.) / 60., (v.pos.x - 10.) / 40.));
        }
    }

    #[test]
    fn automatic_zoom_never_enlarges_and_allows_very_tall_images() {
        let mut view = View::default();
        let area = vec2(900., 600.);
        let mut mode = Mode::Fit;
        let tall = vec2(500., 30_000.);
        assert_eq!(view.scale(mode, vec2(20., 20.), area), 1.);
        assert_eq!(view.scale(Mode::Width, tall, area), 1.);
        let scale = view.scale(mode, tall, area);
        assert_eq!(scale, 0.02);
        view.change(Change::Zoom(0.5), &mut mode, scale, Vec2::ZERO);
        assert_eq!(view.scale(mode, tall, area), scale);
        view.change(Change::Zoom(2.), &mut mode, scale, Vec2::ZERO);
        assert_eq!(view.scale(mode, tall, area), 0.04);
        view.change(Change::ToggleSize, &mut mode, 0.04, Vec2::ZERO);
        assert_eq!(view.scale(mode, tall, area), scale);
    }
}
