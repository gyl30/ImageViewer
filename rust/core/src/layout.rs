use crate::catalog::Photo;
use emath::{Rect, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Home,
    End,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
}

pub enum SelectionScroll {
    Reveal,
    Center,
}

impl SelectionScroll {
    pub fn offset(self, layout: &Layout, index: usize, viewport: Rect) -> f32 {
        match self {
            Self::Reveal => layout.reveal(index, viewport),
            Self::Center => layout.cards[index].center().y - viewport.height() / 2.,
        }
    }
}

pub fn scroll_step(height: f32) -> f32 {
    (height / 20.).floor().max(1.)
}

/// 横向溢出时按 Qt 扣除水平滚动条后的可见高度翻页。
pub fn preview_scroll_step(viewport: Vec2, image: Vec2, page: bool) -> f32 {
    if !page {
        return scroll_step(viewport.y);
    }
    if image.x > viewport.x + 0.5 {
        (viewport.y - SCROLLBAR).max(1.)
    } else {
        viewport.y
    }
}

#[derive(Clone, Copy)]
pub struct BarHeights {
    pub toolbar: f32,
    pub status: f32,
}

impl BarHeights {
    pub const GALLERY: Self = Self {
        toolbar: 37.,
        status: 28.,
    };
    pub const PREVIEW: Self = Self {
        toolbar: 44.,
        status: 28.,
    };

    pub fn for_window(preview: bool) -> Self {
        if preview {
            Self::PREVIEW
        } else {
            Self::GALLERY
        }
    }
}

pub const CURSOR_HIDE_DELAY: std::time::Duration = std::time::Duration::from_secs(2);
pub const SCROLLBAR: f32 = 10.;
const GAP: f32 = 10.0;
const MIN_WIDTH: f32 = 200.0;
pub const MAX_ASPECT: f32 = 100.0;

/// 全屏预览的指针位置以窗口为原点。两条边界之间保持原来的显隐状态。
pub fn reveal_bars(y: f32) -> Option<bool> {
    let y = y.floor();
    if y <= 2. {
        Some(true)
    } else if y > BarHeights::PREVIEW.toolbar + 24. {
        Some(false)
    } else {
        None
    }
}

#[derive(Default)]
pub struct Layout {
    pub cards: Vec<Rect>,
    columns: Vec<Vec<usize>>,
    pending_anchor: Option<Anchor>,
    last_scroll: Option<Rect>,
    prefetch: Vec<usize>,
    pub(crate) width: f32,
    pub height: f32,
}

impl Layout {
    /// 重排前优先保留可见的选中图片，否则保留最靠近视口中心的图片。
    pub fn reflow(
        &mut self,
        photos: &[Photo],
        viewport: Rect,
        size: Vec2,
        selected: Option<usize>,
    ) -> Rect {
        let anchor = self.pending_anchor.take().or_else(|| {
            (viewport.size() != size)
                .then(|| self.anchor(viewport, selected))
                .flatten()
        });
        self.update(photos, size.x);
        let top = anchor.map_or(viewport.top(), |a| a.offset(self, size.y));
        Rect::from_min_size(pos2(0., top), size)
    }

    pub fn removed(&mut self, index: usize, viewport: Rect, selected: Option<usize>) {
        // 删除的卡片不能作为锚点。连续删除时按剩余图片的索引跟踪同一张图。
        let anchor = self
            .pending_anchor
            .take()
            .or_else(|| self.visible_anchor(viewport, selected, Some(index)));
        *self = Self::default();
        self.pending_anchor = anchor.filter(|a| a.index != index).map(|mut a| {
            a.index -= usize::from(a.index > index);
            a
        });
    }

    pub fn update(&mut self, photos: &[Photo], width: f32) {
        let available = (width - 2.0 * GAP).max(1.0);
        let count = ((available / (MIN_WIDTH + GAP)) as usize).max(1);
        let width = ((available + GAP) / count as f32).floor() - GAP;
        if self.width != width || self.columns.len() != count || photos.len() < self.cards.len() {
            self.cards.clear();
            self.last_scroll = None;
            self.columns = vec![Vec::new(); count];
            self.width = width;
            self.height = 0.0;
        }
        self.cards.reserve(photos.len() - self.cards.len());
        for photo in &photos[self.cards.len()..] {
            let (column, top) = self
                .columns
                .iter()
                .enumerate()
                .map(|(column, items)| {
                    let bottom = items.last().map_or(0.0, |&i| self.cards[i].bottom());
                    (column, (bottom + GAP).max(bottom.next_up()))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            let ratio = (photo.height as f32 / photo.width as f32).min(MAX_ASPECT);
            let origin = pos2(GAP + column as f32 * (width + GAP), top);
            // 超过 2^24 像素后，f32 加一可能仍等于原值。
            let height = (width * ratio).floor().max(1.);
            let bottom = (top + height).max(top.next_up());
            let rect = Rect::from_min_max(origin, pos2(origin.x + width, bottom));
            self.height = self.height.max(rect.bottom() + GAP + 50.0);
            self.columns[column].push(self.cards.len());
            self.cards.push(rect);
        }
    }

    pub fn visible(&self, viewport: Rect) -> impl Iterator<Item = usize> + '_ {
        self.columns
            .iter()
            .filter(move |column| {
                viewport.is_positive()
                    && column.first().is_some_and(|&i| {
                        self.cards[i].right() > viewport.left()
                            && self.cards[i].left() < viewport.right()
                    })
            })
            .flat_map(move |column| {
                let start = column.partition_point(|&i| self.cards[i].bottom() <= viewport.top());
                column[start..]
                    .iter()
                    .copied()
                    .take_while(move |&i| self.cards[i].top() < viewport.bottom())
            })
    }

    pub fn prefetch(&mut self, viewport: Rect) -> &[usize] {
        if self.last_scroll != Some(viewport) {
            self.prefetch = self
                .last_scroll
                .filter(|previous| previous.size() == viewport.size())
                .map(|previous| self.ahead(previous, viewport))
                .unwrap_or_default();
            self.last_scroll = Some(viewport);
        }
        &self.prefetch
    }

    fn ahead(&self, previous: Rect, viewport: Rect) -> Vec<usize> {
        let delta = viewport.top() - previous.top();
        if delta.abs() == viewport.height() {
            return self
                .visible(viewport.translate(vec2(0., delta)))
                .filter(|&i| !self.cards[i].intersect(viewport).is_positive())
                .take(2)
                .collect();
        }
        if !previous.intersect(viewport).is_positive() {
            return Vec::new();
        }
        let down = delta > 0.;
        let mut strip = viewport;
        let distance = viewport.height() * 0.25;
        if down {
            strip.min.y = viewport.bottom();
            strip.max.y += distance;
        } else {
            strip.max.y = viewport.top();
            strip.min.y -= distance;
        }
        self.visible(strip)
            .filter_map(|i| {
                let card = self.cards[i];
                let gap = if down {
                    card.top() - viewport.bottom()
                } else {
                    viewport.top() - card.bottom()
                };
                (gap >= 0.).then_some((i, gap))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .into_iter()
            .collect()
    }

    pub fn neighbor(&self, current: Option<usize>, key: Key, viewport: Rect) -> Option<usize> {
        match key {
            Key::Home => return (!self.cards.is_empty()).then_some(0),
            Key::End => return self.cards.len().checked_sub(1),
            _ => {}
        }
        let Some(i) = current else {
            return self
                .visible(viewport)
                .min_by_key(|&i| (self.cards[i].top() < viewport.top(), i));
        };
        let card = *self.cards.get(i)?;
        let col = ((card.left() - GAP) / (self.width + GAP)).round() as usize;
        match key {
            Key::ArrowUp | Key::ArrowDown => {
                let column = &self.columns[col];
                let slot = column.binary_search(&i).ok()?;
                let adjacent = if key == Key::ArrowUp {
                    slot.checked_sub(1)?
                } else {
                    slot + 1
                };
                column.get(adjacent).copied()
            }
            Key::ArrowLeft | Key::ArrowRight => {
                let adjacent = if key == Key::ArrowLeft {
                    col.checked_sub(1)?
                } else {
                    col + 1
                };
                let column = self.columns.get(adjacent)?;
                let y = card.center().y;
                let slot = column.partition_point(|&i| self.cards[i].center().y < y);
                let distance = |i: usize| (self.cards[i].center().y - y).abs();
                column[slot.saturating_sub(1)..(slot + 1).min(column.len())]
                    .iter()
                    .copied()
                    .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
            }
            _ => None,
        }
    }

    pub fn reveal(&self, i: usize, viewport: Rect) -> f32 {
        let min = self.cards[i].bottom() + GAP - viewport.height();
        let max = self.cards[i].top() - GAP;
        viewport.top().max(min).min(max)
    }

    pub fn anchor(&self, viewport: Rect, selected: Option<usize>) -> Option<Anchor> {
        self.visible_anchor(viewport, selected, None)
    }

    fn visible_anchor(
        &self,
        viewport: Rect,
        selected: Option<usize>,
        removed: Option<usize>,
    ) -> Option<Anchor> {
        let y = viewport.center().y;
        let i = self
            .visible(viewport)
            .filter(|&i| Some(i) != removed)
            .min_by_key(|&i| {
                let delta = (self.cards[i].center() - viewport.center()).abs();
                (Some(i) != selected, delta.y as i32, delta.x as i32, i)
            })?;
        let card = self.cards[i];
        let point = y.clamp(card.top(), card.bottom());
        Some(Anchor {
            index: i,
            image_fraction: (point - card.top()) / card.height(),
            screen_fraction: (point - viewport.top()) / viewport.height(),
        })
    }
}

pub struct Anchor {
    pub index: usize,
    image_fraction: f32,
    screen_fraction: f32,
}

impl Anchor {
    pub fn offset(&self, layout: &Layout, height: f32) -> f32 {
        let card = layout.cards[self.index];
        card.top() + self.image_fraction * card.height() - self.screen_fraction * height
    }
}
