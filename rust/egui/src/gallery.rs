use imageviewer_core::{layout, thumbnails};

use eframe::egui::{
    self, Align2, CursorIcon, FontId, Key, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    pos2,
    scroll_area::{ScrollBarVisibility, ScrollSource},
    vec2,
};

use crate::{Action, catalog::Photo};
use layout::{Layout, SelectionScroll};
use thumbnails::{Thumbnails, Tile};

pub struct Gallery {
    layout: Layout,
    thumbnails: Thumbnails<egui::TextureHandle>,
    viewport: Rect,
    selection: Option<usize>,
    selection_scroll: Option<SelectionScroll>,
    menu_target: Option<usize>,
}

impl Gallery {
    pub fn new(cache_dir: Option<std::path::PathBuf>) -> std::io::Result<Self> {
        Ok(Self {
            layout: Layout::default(),
            thumbnails: Thumbnails::new(cache_dir)?,
            viewport: Rect::ZERO,
            selection: None,
            selection_scroll: None,
            menu_target: None,
        })
    }

    pub fn reset(&mut self) {
        self.layout = Layout::default();
        self.viewport = Rect::ZERO;
        self.thumbnails.reset();
        self.selection = None;
        self.menu_target = None;
        self.selection_scroll = None;
    }

    pub fn clear_cache(&mut self) {
        self.thumbnails.clear();
    }

    pub fn focus(&mut self, index: usize) {
        self.selection = Some(index);
        self.selection_scroll = Some(SelectionScroll::Center);
    }

    pub fn selected(&self) -> Option<usize> {
        self.selection
    }

    pub fn removed(&mut self, index: usize, len: usize) {
        self.layout.removed(index, self.viewport, self.selection);
        self.menu_target = None;
        if let Some(selected) = self.selection {
            if index == selected {
                self.selection = len.checked_sub(1).map(|last| last.min(index));
                self.selection_scroll = Some(SelectionScroll::Reveal);
            } else if index < selected {
                self.selection = Some(selected - 1);
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        photos: &[Photo],
        blocked: bool,
        mut menu: impl FnMut(&mut Ui, Option<usize>) -> Option<Action>,
    ) -> Option<Action> {
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let size = ui.available_size() - vec2(layout::SCROLLBAR, 0.0);
        if photos.is_empty() || size.x < 1.0 || size.y < 1.0 {
            return None;
        }
        let previous = self.selection;
        self.viewport = self
            .layout
            .reflow(photos, self.viewport, size, self.selection);
        let mut offset = self.viewport.top();
        if let (Some(mode), Some(i)) = (self.selection_scroll.take(), self.selection) {
            offset = mode.offset(&self.layout, i, self.viewport);
        }
        let mut action = None;
        if !blocked && ui.ctx().current_pass_index() == 0 && !egui::Popup::is_any_open(ui.ctx()) {
            action = self.keyboard(ui, photos, &mut offset);
        }
        offset = offset.clamp(0.0, (self.layout.height - size.y).max(0.0));

        let result = ScrollArea::vertical()
            .id_salt("waterfall")
            .content_margin(0)
            .auto_shrink([false, false])
            .scroll_source(ScrollSource::ALL)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .vertical_scroll_offset(offset)
            .show_viewport(ui, |ui, viewport| {
                let mut visible = self.layout.visible(viewport).collect::<Vec<_>>();
                visible.sort_unstable_by_key(|&i| {
                    (self.layout.cards[i].center().y - viewport.center().y).abs() as u32
                });
                let ctx = ui.ctx();
                self.thumbnails.receive(|p| {
                    let data = egui::ColorImage::from_rgba_unmultiplied(
                        [p.width() as usize, p.height() as usize],
                        &p,
                    );
                    ctx.load_texture("thumbnail", data, egui::TextureOptions::LINEAR)
                });
                self.thumbnails.request(
                    photos,
                    &visible,
                    self.layout.cards[0].width() * ctx.pixels_per_point(),
                    ctx.input(|i| i.max_texture_side as u32),
                    crate::repaint(ctx),
                );

                let size = vec2(viewport.width(), self.layout.height.max(viewport.height()));
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let hovered = response.hover_pos().and_then(|point| {
                    visible
                        .iter()
                        .copied()
                        .find(|&i| self.layout.cards[i].contains(point - rect.min.to_vec2()))
                });
                if let Some(i) = hovered {
                    response
                        .clone()
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text_at_pointer(photos[i].path.to_string_lossy());
                }
                if !blocked {
                    if response.clicked_by(egui::PointerButton::Primary)
                        || (response.secondary_clicked() && hovered.is_some())
                    {
                        self.selection = hovered;
                    }
                    if response.double_clicked() {
                        action = hovered.map(Action::Preview);
                    }
                    if response.secondary_clicked() {
                        self.menu_target = hovered;
                    }
                    response.context_menu(|ui| {
                        action = menu(ui, self.menu_target);
                    });
                }
                for i in visible {
                    let card = self.layout.cards[i].translate(rect.min.to_vec2());
                    paint(
                        ui,
                        card,
                        &photos[i],
                        self.thumbnails.tile(&photos[i]),
                        self.selection == Some(i),
                        hovered == Some(i),
                    );
                }
            });
        self.viewport =
            Rect::from_min_size(Pos2::ZERO + result.state.offset, result.inner_rect.size());
        if let Some(i) = self.selection
            && !self.layout.cards[i].intersect(self.viewport).is_positive()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            self.selection = None;
        }
        if self.selection != previous {
            ui.ctx().request_repaint();
        }
        action
    }

    fn keyboard(&mut self, ui: &Ui, photos: &[Photo], offset: &mut f32) -> Option<Action> {
        ui.input(|input| {
            if !input.focused {
                return None;
            }
            input.events.iter().enumerate().find_map(|(index, event)| {
                if crate::ui::copy_requested(input, index) {
                    return Some(Action::Copy(photos[self.selection?].path.clone()));
                }
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return None;
                };
                if modifiers.alt || modifiers.command || modifiers.ctrl {
                    return None;
                }
                self.key(*key, modifiers.shift, photos, offset)
            })
        })
    }

    fn key(&mut self, key: Key, shift: bool, photos: &[Photo], offset: &mut f32) -> Option<Action> {
        let viewport = Rect::from_min_size(pos2(0., *offset), self.viewport.size());
        match key {
            Key::G => *offset = if shift { self.layout.height } else { 0.0 },
            _ if shift => {}
            Key::J => *offset += layout::scroll_step(self.viewport.height()),
            Key::K => *offset -= layout::scroll_step(self.viewport.height()),
            Key::PageUp => *offset -= self.viewport.height(),
            Key::PageDown => *offset += self.viewport.height(),
            Key::Enter | Key::Space => return self.selection.map(Action::Preview),
            Key::Delete => return Some(Action::Trash(photos[self.selection?].path.clone())),
            key => {
                let key = match key {
                    Key::ArrowUp => layout::Key::ArrowUp,
                    Key::ArrowDown => layout::Key::ArrowDown,
                    Key::ArrowLeft => layout::Key::ArrowLeft,
                    Key::ArrowRight => layout::Key::ArrowRight,
                    Key::Home => layout::Key::Home,
                    Key::End => layout::Key::End,
                    _ => return None,
                };
                let target = self.layout.neighbor(self.selection, key, viewport)?;
                self.selection = Some(target);
                *offset = self.layout.reveal(target, viewport);
            }
        }
        *offset = offset.clamp(0., (self.layout.height - viewport.height()).max(0.));
        if self.selection.is_some_and(|i| {
            let visible = Rect::from_min_size(pos2(0., *offset), viewport.size());
            !self.layout.cards[i].intersect(visible).is_positive()
        }) {
            self.selection = None;
        }
        None
    }
}

fn paint(
    ui: &Ui,
    rect: Rect,
    photo: &Photo,
    tile: Option<&Tile<egui::TextureHandle>>,
    selected: bool,
    hovered: bool,
) {
    let visuals = ui.visuals();
    if let Some(texture) = tile.and_then(|t| t.texture.as_ref()) {
        let aspect = photo.height as f32 / photo.width as f32;
        let uv = Rect::from_min_max(
            Pos2::ZERO,
            pos2(1.0, (layout::MAX_ASPECT / aspect).min(1.0)),
        );
        egui::Image::new(texture)
            .uv(uv)
            .corner_radius(6)
            .paint_at(ui, rect);
    } else {
        ui.painter().rect_filled(rect, 6, visuals.faint_bg_color);
        if rect.height() >= 32.0 && rect.width() >= 80.0 {
            let text = if tile.is_some() {
                "无法读取"
            } else {
                "正在加载…"
            };
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(12.0),
                visuals.text_color(),
            );
        }
    }
    if rect.height() >= 3.0 {
        let border = if selected {
            Stroke::new(2.0, visuals.hyperlink_color)
        } else if hovered {
            Stroke::new(1.0, visuals.text_color())
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        ui.painter()
            .rect_stroke(rect, 6, border, StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photos(count: usize) -> Vec<Photo> {
        (0..count)
            .map(|i| Photo {
                path: format!("missing-photo-{i}.png").into(),
                width: 100,
                height: 100,
                bytes: 0,
            })
            .collect()
    }

    #[test]
    fn batch_placement_preserves_long_cards_and_adjacent_columns() {
        let mut photos = photos(500);
        photos[0].width = 1;
        photos[0].height = 100_000_000;
        let mut layout = Layout::default();
        layout.update(&photos[..2], 440.0);
        layout.update(&photos, 440.0);
        assert_eq!(layout.cards[0].height(), 20500.0);
        assert_eq!(
            layout.cards[2],
            Rect::from_min_size(pos2(225.0, 225.0), vec2(205.0, 205.0))
        );
        let viewport = Rect::from_min_size(pos2(0.0, 440.0), vec2(440.0, 200.0));
        assert_eq!(layout.visible(viewport).collect::<Vec<_>>(), [0, 3]);
        let mut fresh = Layout::default();
        fresh.update(&photos, 440.0);
        assert_eq!(layout.cards, fresh.cards);
    }

    fn press(
        gallery: &mut Gallery,
        photos: &[Photo],
        ctx: &egui::Context,
        size: egui::Vec2,
        keys: &[(Key, egui::Modifiers)],
    ) -> Option<Action> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events: keys
                .iter()
                .map(|&(key, modifiers)| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                })
                .collect(),
            ..Default::default()
        };
        let mut action = None;
        let _ = ctx.run_ui(input, |ui| {
            action = gallery.ui(ui, photos, false, |_, _| None);
        });
        action
    }

    #[test]
    fn gallery_deletion_preserves_the_closest_surviving_visible_photo() {
        let ctx = egui::Context::default();
        let mut gallery = Gallery::new(None).unwrap();
        let mut photos = photos(12);
        let size = vec2(250., 820.);
        gallery.focus(5);
        press(&mut gallery, &photos, &ctx, size, &[]);
        // 略向下滚动，让下一张成为离视口中心最近的幸存卡片。
        press(
            &mut gallery,
            &photos,
            &ctx,
            size,
            &[(Key::J, egui::Modifiers::NONE)],
        );
        let y = gallery.layout.cards[6].top() - gallery.viewport.top();
        photos.remove(5);
        gallery.removed(5, photos.len());
        press(&mut gallery, &photos, &ctx, size, &[]);
        assert_eq!(gallery.layout.cards[5].top() - gallery.viewport.top(), y);
    }

    #[test]
    fn gallery_keys_use_press_order_and_modifiers_even_when_released_before_redraw() {
        use egui::Modifiers;
        let ctx = egui::Context::default();
        let mut gallery = Gallery::new(None).unwrap();
        let photos = photos(12);
        let size = vec2(510., 550.);
        let open = [(Key::End, Modifiers::NONE), (Key::Enter, Modifiers::NONE)];
        assert!(matches!(
            press(&mut gallery, &photos, &ctx, size, &open),
            Some(Action::Preview(11))
        ));
        let ctrl_delete = [(Key::Delete, Modifiers::CTRL)];
        assert!(press(&mut gallery, &photos, &ctx, size, &ctrl_delete).is_none());
    }

    #[test]
    fn arrow_keys_open_and_delete_the_visible_selection() {
        let ctx = egui::Context::default();
        let mut gallery = Gallery::new(None).unwrap();
        let photos = photos(100);
        let mut key = |key| {
            let action = press(
                &mut gallery,
                &photos,
                &ctx,
                vec2(510., 550.),
                &[(key, egui::Modifiers::NONE)],
            );
            (gallery.selected(), action)
        };
        assert_eq!(key(Key::ArrowDown).0, Some(0));
        assert_eq!(key(Key::ArrowRight).0, Some(1));
        assert_eq!(key(Key::ArrowDown).0, Some(3));
        assert_eq!(key(Key::ArrowLeft).0, Some(2));
        assert!(matches!(key(Key::Enter).1, Some(Action::Preview(2))));
        assert_eq!(key(Key::End).0, Some(99));
        assert!(matches!(key(Key::Delete).1,Some(Action::Trash(path)) if path == photos[99].path));
        gallery.removed(99, 99);
        assert_eq!(gallery.selected(), Some(98));
        gallery.removed(12, 98);
        assert_eq!(gallery.selected(), Some(97));
        gallery.reset();
        assert_eq!(gallery.selected(), None);
    }
}
