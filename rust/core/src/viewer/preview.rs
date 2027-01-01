use super::{Action, Card, Picture};
use crate::{
    catalog::{Catalog, name},
    media::{Band, FileVersion, FrameExtent, PreviewStream, PreviewTarget, TEXTURE_LIMIT},
    source::Source,
    thumbnails::{PreviewThumbnail, Thumbnails},
    view::{Change, Mode, PreviewSettings, Region, View, zoom_label},
};
use emath::{Rect, Vec2, pos2, vec2};
use image::{RgbaImage, imageops};
use std::{
    sync::{Arc, mpsc::TryRecvError},
    time::{Duration, Instant},
};

fn needs_region(image: &RgbaImage) -> bool {
    image.width().max(image.height()) > TEXTURE_LIMIT
}

struct Overview {
    size: (u32, u32),
    row_version: Option<FileVersion>,
    scale: f32,
    ready: Option<(Band, Arc<RgbaImage>)>,
    pending: Option<Band>,
}

impl Overview {
    fn detail(
        &mut self,
        region: Region,
        request: impl FnOnce(PreviewTarget),
    ) -> Option<(&Arc<RgbaImage>, u32)> {
        let rows = region.rows();
        let covers = |band: Band| band.first <= rows.start && rows.end <= band.end;
        let ready = self.ready.as_ref().filter(|(band, _)| covers(*band));
        let full = self.size.1;
        let Some(version) = self.row_version else {
            if self.pending.is_none() {
                request(PreviewTarget::Limit(u32::MAX));
                self.pending = Some(Band {
                    first: 0,
                    end: full,
                    full,
                });
            }
            return None;
        };
        let margin = (rows.end - rows.start).min(1024);
        // 当前行仍可显示时提前补齐下一屏，避免连续翻页时闪回底图。
        let near_edge = ready.is_none_or(|(band, _)| {
            (band.first > 0 && rows.start - band.first <= margin / 2)
                || (band.end < full && band.end - rows.end <= margin / 2)
        });
        if near_edge && !self.pending.is_some_and(covers) {
            let band = Band {
                first: rows.start.saturating_sub(margin),
                end: (rows.end + margin).min(full),
                full,
            };
            request(PreviewTarget::Rows { version, band });
            self.pending = Some(band);
        }
        ready.map(|(band, pixels)| (pixels, band.first))
    }
}

pub(super) struct Preview {
    pub source: Source,
    pub index: usize,
    pub playing: bool,
    pub focus_requested: bool,
    pub wheel: super::PageWheel,
    status: String,
    pub notice: Option<super::Notice>,
    frames: PreviewStream,
    next_frame: Instant,
    slide_start: Option<Instant>,
    menu_open: bool,
    pub pointer: Option<[f32; 2]>,
    hint_at: Option<Instant>,
    view: View,
    image: Option<Picture>,
    pub last_frame: Option<Card>,
    thumbnail: Option<PreviewThumbnail<Picture>>,
    cached_region: Option<(Region, Picture)>,
    original: Vec2,
    viewport: Rect,
    scale: f32,
    overview: Option<Overview>,
}

impl Preview {
    pub fn new(source: Source, index: usize, frames: PreviewStream) -> Self {
        Self {
            source,
            index,
            playing: false,
            focus_requested: false,
            wheel: Default::default(),
            status: String::new(),
            notice: None,
            frames,
            next_frame: Instant::now(),
            slide_start: None,
            menu_open: false,
            pointer: None,
            hint_at: Some(Instant::now() + Duration::from_millis(200)),
            view: View::default(),
            image: None,
            last_frame: None,
            thumbnail: None,
            cached_region: None,
            original: Vec2::ZERO,
            viewport: Rect::ZERO,
            scale: 1.,
            overview: None,
        }
    }

    pub fn continue_from(&mut self, previous: &mut Self, activate: bool) {
        self.focus_requested = activate || previous.focus_requested;
        self.playing = previous.playing;
        self.wheel = previous.wheel;
        self.wheel.reset_motion();
        if !activate && self.index != previous.index && previous.image.is_some() {
            self.last_frame = previous.last_frame.take();
        }
    }

    pub fn status(&self, catalog: &Catalog) -> String {
        if self.image.is_some() {
            self.status.clone()
        } else if self.frames.pending() && self.hint_at.is_none() {
            self.title(catalog)
        } else {
            String::new()
        }
    }

    pub fn message(&self) -> String {
        if self.image.is_none() && !self.frames.pending() {
            self.status.clone()
        } else {
            String::new()
        }
    }

    pub fn zoom_label(&self) -> Option<String> {
        self.image.as_ref().map(|_| zoom_label(self.scale))
    }

    pub fn busy(&self) -> bool {
        self.frames.pending() || self.playing || self.notice.is_some()
    }

    pub fn title(&self, catalog: &Catalog) -> String {
        let file = name(self.source.path(catalog, self.index));
        if self.image.is_none() {
            return if self.frames.pending() {
                format!("正在打开 {file}…")
            } else {
                "加载图片失败".into()
            };
        }
        format!(
            "Viewer - {file} ({}x{}) [{}/{}]",
            self.original.x,
            self.original.y,
            self.index + 1,
            self.source.count(catalog)
        )
    }

    pub fn tick(&mut self, now: Instant, catalog: &Catalog, thumbs: &Thumbnails<Picture>) -> bool {
        let expired = self.notice.take_if(|n| now >= n.until).is_some();
        let hint = self.image.is_none() && self.hint_at.take_if(|t| now >= *t).is_some();
        if hint {
            self.last_frame = None;
        }
        if self.receive_frame(now) {
            return true;
        }
        if self.image.is_none()
            && self.thumbnail.is_none()
            && self.frames.pending()
            && let Some(version) = self.frames.loading_version()
            && let Some(i) = self.source.gallery_index(catalog, self.index)
            && let Some(thumbnail) = thumbs.preview(&catalog.photos()[i], version)
        {
            self.thumbnail = Some(thumbnail);
            return true;
        }
        expired || hint
    }

    pub(super) fn poll_first_frame(&mut self) -> bool {
        self.image.is_none() && self.receive_frame(Instant::now())
    }

    fn receive_frame(&mut self, now: Instant) -> bool {
        if now < self.next_frame {
            return false;
        }
        match self.frames.try_recv() {
            Ok(Ok(frame)) => {
                self.overview = match frame.extent {
                    FrameExtent::Rows(band) => {
                        if let Some(overview) = &mut self.overview {
                            self.cached_region = None;
                            overview.ready = Some((band, frame.pixels));
                            overview.pending = None;
                        }
                        return true;
                    }
                    FrameExtent::Overview { size, row_version } => Some(Overview {
                        size,
                        row_version,
                        scale: (frame.pixels.width() as f32 / size.0 as f32)
                            .min(frame.pixels.height() as f32 / size.1 as f32),
                        ready: None,
                        pending: None,
                    }),
                    FrameExtent::Full => None,
                };
                let (w, h) = self
                    .overview
                    .as_ref()
                    .map_or_else(|| frame.pixels.dimensions(), |o| o.size);
                self.original = vec2(w as f32, h as f32);
                self.cached_region = None;
                let mut picture = Picture::new(if needs_region(&frame.pixels) {
                    frame.pixels
                } else {
                    oriented(frame.pixels, &self.view)
                });
                picture.still = frame.delay.is_none();
                self.image = Some(picture);
                self.status = frame.status;
                if let Some(delay) = frame.delay {
                    self.next_frame = now + delay;
                }
            }
            Ok(Err(e)) => {
                self.overview = None;
                self.status = e;
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {}
        }
        self.last_frame = None;
        self.thumbnail = None;
        self.slide_start.get_or_insert(now);
        true
    }

    pub fn restart_slide(&mut self, now: Instant) {
        self.slide_start = self.slide_start.map(|_| now);
    }

    pub fn due(&mut self, now: Instant, settings: &PreviewSettings, menu_open: bool) -> bool {
        if std::mem::replace(&mut self.menu_open, menu_open) && !menu_open {
            self.restart_slide(now);
        }
        !menu_open
            && self.playing
            && self.slide_start.is_some_and(|start| {
                now.duration_since(start) >= Duration::from_secs_f64(settings.seconds)
            })
    }

    pub fn loading_card(&mut self, mode: Mode) -> Option<Card> {
        let Some(thumb) = self.thumbnail.as_ref().filter(|_| mode == Mode::Fit) else {
            return self.last_frame.clone();
        };
        self.last_frame = None;
        Some(Card::new(
            self.index,
            thumb.bounds(self.viewport),
            false,
            String::new(),
            Some(thumb.texture.clone()),
        ))
    }

    pub fn card(
        &mut self,
        viewport: Rect,
        mode: Mode,
        request: impl FnOnce(&Source, usize, PreviewTarget) -> PreviewStream,
    ) -> Option<Card> {
        self.viewport = viewport;
        let image = self.image.as_ref()?;
        self.scale = self.view.scale(mode, self.original, viewport.size());
        let size = self.view.size(self.original) * self.scale;
        let mut rect = self.view.bounds(viewport, size);
        let pixels = if let Some(overview) = self.overview.as_mut().filter(|o| self.scale > o.scale)
        {
            let (region, destination) =
                Region::for_size(overview.size, rect, viewport, self.view.uv(), TEXTURE_LIMIT);
            overview
                .detail(region, |target| {
                    self.frames = request(&self.source, self.index, target);
                })
                .map(|(pixels, first)| (region, destination, pixels, first))
        } else if needs_region(&image.pixels) {
            let (region, destination) =
                Region::visible(&image.pixels, rect, viewport, self.view.uv(), TEXTURE_LIMIT);
            Some((region, destination, &image.pixels, 0))
        } else {
            None
        };
        let cropped;
        let image = if let Some((region, destination, pixels, first)) = pixels {
            rect = destination;
            match &mut self.cached_region {
                Some((previous, texture)) if *previous == region => texture,
                cache => {
                    let local = region.relative_to(first);
                    let mut picture = if local.full_rows(pixels, TEXTURE_LIMIT)
                        && self.view.uv() == View::default().uv()
                    {
                        Picture {
                            rows: local.rows(),
                            ..Picture::new(pixels.clone())
                        }
                    } else {
                        let crop = Arc::new(local.pixels(pixels, TEXTURE_LIMIT));
                        Picture::new(oriented(crop, &self.view))
                    };
                    picture.still = image.still;
                    &cache.insert((region, picture)).1
                }
            }
        } else if rect.size().max_elem() > TEXTURE_LIMIT as f32 {
            // 底图已经转正。等待细节时也要裁剪，否则放大后的矩形会溢出 Slint 的坐标范围。
            let (region, destination) = Region::visible(
                &image.pixels,
                rect,
                viewport,
                View::default().uv(),
                TEXTURE_LIMIT,
            );
            rect = destination;
            cropped = Picture {
                still: image.still,
                ..Picture::new(region.pixels(&image.pixels, TEXTURE_LIMIT))
            };
            &cropped
        } else {
            image
        };
        let card = Card::new(self.index, rect, false, String::new(), Some(image.clone()));
        self.last_frame = Some(card.clone());
        Some(card)
    }

    fn wheel(&mut self, dy: f32) -> Option<Action> {
        let overflow = self.view.size(self.original) * self.scale - self.viewport.size();
        if overflow.max_elem() > 0.5 {
            self.wheel.reset_motion();
            let delta = if overflow.y > 0.5 {
                vec2(0., -dy)
            } else {
                vec2(-dy, 0.)
            };
            self.view.pan(delta, overflow);
            return None;
        }

        self.wheel.turn(dy, Instant::now())
    }

    pub fn input(&mut self, action: Action, settings: &mut PreviewSettings) -> Option<Action> {
        use Action::*;
        let anchor = match action {
            ZoomAt(_, [x, y]) | ToggleFit([x, y]) => pos2(x, y) - self.viewport.center(),
            _ => Vec2::ZERO,
        };
        let change = match action {
            Slideshow => {
                self.playing = !self.playing;
                self.restart_slide(Instant::now());
                return None;
            }
            Wheel(dy) if dy.is_finite() && dy != 0. => return self.wheel(dy),
            ScrollPreview { up, page } => {
                let step = crate::layout::preview_scroll_step(
                    self.viewport.size(),
                    self.view.size(self.original) * self.scale,
                    page,
                );
                return Some(Pan(0., if up { step } else { -step }));
            }
            Pan(x, y) if self.image.is_some() => {
                self.wheel.reset_motion();
                let overflow = self.view.size(self.original) * self.scale - self.viewport.size();
                self.view.pan(vec2(x, y), overflow);
                return None;
            }
            _ => action.view_change(self.image.is_some())?,
        };
        self.wheel.reset_motion();
        if matches!(
            change,
            Change::Left | Change::Right | Change::Horizontal | Change::Vertical
        ) {
            self.last_frame = None;
            self.cached_region = None;
            if let Some(old) = self.image.take_if(|image| !needs_region(&image.pixels)) {
                let mut operation = View::default();
                operation.change(change, &mut settings.mode, 1., Vec2::ZERO);
                self.image = Some(Picture {
                    still: old.still,
                    ..Picture::new(oriented(old.pixels, &operation))
                });
            }
        }
        self.view
            .change(change, &mut settings.mode, self.scale, anchor);
        if self.image.is_some() {
            self.scale = self
                .view
                .scale(settings.mode, self.original, self.viewport.size());
        }
        None
    }
}

// 用左上和右上两点确定八种朝向，动图的后续帧沿用相同变换。
fn oriented(mut pixels: Arc<RgbaImage>, view: &View) -> Arc<RgbaImage> {
    let [a, b, ..] = view.uv();
    if a.x == b.x {
        pixels = Arc::new(if a.x == 0. {
            imageops::rotate90(&*pixels)
        } else {
            imageops::rotate270(&*pixels)
        });
        if a.x == a.y {
            imageops::flip_horizontal_in_place(Arc::make_mut(&mut pixels));
        }
    } else {
        if a.x == 1. {
            imageops::flip_horizontal_in_place(Arc::make_mut(&mut pixels));
        }
        if a.y == 1. {
            imageops::flip_vertical_in_place(Arc::make_mut(&mut pixels));
        }
    }
    pixels
}

impl Action {
    /// 加载期间也允许改变显示模式，变换像素则必须等到首帧到达。
    pub fn view_change(&self, loaded: bool) -> Option<Change> {
        use Action::*;
        Some(match *self {
            Original => Change::Mode(Mode::Actual),
            Fit => Change::Mode(Mode::Fit),
            FitWidth => Change::Mode(Mode::Width),
            _ if !loaded => return None,
            Zoom(factor) | ZoomAt(factor, _) if factor.is_finite() && factor > 0. => {
                Change::Zoom(factor)
            }
            ToggleFit(_) => Change::ToggleSize,
            RotateLeft => Change::Left,
            RotateRight => Change::Right,
            FlipH => Change::Horizontal,
            FlipV => Change::Vertical,
            _ => return None,
        })
    }
}
