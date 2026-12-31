use super::{Action, Card, Picture};
use crate::{
    catalog::{Catalog, name},
    media::PreviewStream,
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

const TEXTURE_LIMIT: u32 = 8192;

fn needs_region(image: &RgbaImage) -> bool {
    image.width().max(image.height()) > TEXTURE_LIMIT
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
    overview_scale: Option<f32>,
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
            overview_scale: None,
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
                let (w, h) = frame
                    .overview_of
                    .unwrap_or_else(|| frame.pixels.dimensions());
                self.original = vec2(w as f32, h as f32);
                self.overview_scale = frame.overview_of.map(|_| {
                    (frame.pixels.width() as f32 / self.original.x)
                        .min(frame.pixels.height() as f32 / self.original.y)
                });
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

    pub fn needs_detail(&self) -> bool {
        self.overview_scale.is_some_and(|limit| self.scale > limit)
    }

    pub fn load_detail(&mut self, frames: PreviewStream) {
        self.overview_scale = None;
        self.frames = frames;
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

    pub fn card(&mut self, viewport: Rect, mode: Mode) -> Option<Card> {
        self.viewport = viewport;
        let image = self.image.as_ref()?;
        self.scale = self.view.scale(mode, self.original, viewport.size());
        let size = self.view.size(self.original) * self.scale;
        let mut rect = self.view.bounds(viewport, size);
        let image = if needs_region(&image.pixels) {
            let (region, destination) =
                Region::visible(&image.pixels, rect, viewport, self.view.uv(), TEXTURE_LIMIT);
            rect = destination;
            match &mut self.cached_region {
                Some((previous, texture)) if *previous == region => texture,
                cache => {
                    let pixels = Arc::new(region.pixels(&image.pixels, TEXTURE_LIMIT));
                    let picture = Picture::new(oriented(pixels, &self.view));
                    &cache.insert((region, picture)).1
                }
            }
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
