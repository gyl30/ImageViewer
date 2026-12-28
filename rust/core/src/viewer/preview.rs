use super::{Action, Card, Picture};
use crate::{
    catalog::{Catalog, name},
    media::{self, Frame},
    source::Source,
    view::{Change, Mode, PreviewSettings, Region, View, zoom_label},
    worker::{Results, Worker},
};
use emath::{Rect, Vec2, pos2, vec2};
use image::{RgbaImage, imageops};
use std::{
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

pub(super) struct Preview {
    pub source: Source,
    pub index: usize,
    pub playing: bool,
    pub focus_requested: bool,
    pub last_page: Option<Instant>,
    status: String,
    pub notice: Option<super::Notice>,
    frames: Option<Results<Result<Frame, String>>>,
    next_frame: Instant,
    slide_start: Option<Instant>,
    menu_open: bool,
    wheel_remainder: f32,
    pub pointer: Option<[f32; 2]>,
    hint_at: Option<Instant>,
    view: View,
    image: Option<Picture>,
    cached_region: Option<(Region, Picture)>,
    original: Vec2,
    viewport: Rect,
    scale: f32,
}

impl Preview {
    pub fn new(source: Source, index: usize, catalog: &Catalog, worker: &Worker) -> Self {
        let path = source.path(catalog, index).to_owned();
        let frames = worker.start(
            || {},
            move |_, send| {
                if let Err(e) = media::full_preview(&path, |f| send(Ok(f))) {
                    send(Err(e));
                }
            },
        );
        Self {
            source,
            index,
            playing: false,
            focus_requested: false,
            last_page: None,
            status: String::new(),
            notice: None,
            frames: Some(frames),
            next_frame: Instant::now(),
            slide_start: None,
            menu_open: false,
            wheel_remainder: 0.,
            pointer: None,
            hint_at: Some(Instant::now() + Duration::from_millis(200)),
            view: View::default(),
            image: None,
            cached_region: None,
            original: Vec2::ZERO,
            viewport: Rect::ZERO,
            scale: 1.,
        }
    }

    pub fn status(&self, catalog: &Catalog) -> String {
        if self.image.is_some() {
            self.status.clone()
        } else if self.frames.is_some() && self.hint_at.is_none() {
            self.title(catalog)
        } else {
            String::new()
        }
    }

    pub fn message(&self) -> String {
        if self.image.is_none() && self.frames.is_none() {
            self.status.clone()
        } else {
            String::new()
        }
    }

    pub fn zoom_label(&self) -> Option<String> {
        self.image.as_ref().map(|_| zoom_label(self.scale))
    }

    pub fn busy(&self) -> bool {
        self.frames.is_some() || self.playing || self.notice.is_some()
    }

    pub fn title(&self, catalog: &Catalog) -> String {
        let file = name(self.source.path(catalog, self.index));
        if self.image.is_none() {
            return if self.frames.is_some() {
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

    pub fn tick(&mut self, now: Instant) -> bool {
        let expired = self.notice.take_if(|n| now >= n.until).is_some();
        let hint = self.image.is_none() && self.hint_at.take_if(|t| now >= *t).is_some();
        self.receive_frame(now) || expired || hint
    }

    fn receive_frame(&mut self, now: Instant) -> bool {
        if now < self.next_frame {
            return false;
        }
        let Some(frames) = &self.frames else {
            return false;
        };
        match frames.messages.try_recv() {
            Ok(Ok(frame)) => {
                self.original = vec2(frame.pixels.width() as f32, frame.pixels.height() as f32);
                self.cached_region = None;
                self.image = Some(Picture::new(oriented(frame.pixels, &self.view)));
                self.status = frame.status;
                if let Some(delay) = frame.delay {
                    self.next_frame = now + delay;
                } else {
                    self.frames = None;
                }
            }
            Ok(Err(e)) => {
                self.status = e;
                self.frames = None;
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                self.frames = None;
            }
        }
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

    pub fn card(&mut self, viewport: Rect, mode: Mode) -> Option<Card> {
        self.viewport = viewport;
        let image = self.image.as_ref()?;
        self.scale = self.view.scale(mode, self.original, viewport.size());
        let size = self.view.size(self.original) * self.scale;
        let mut rect = self.view.bounds(viewport, size);
        const LIMIT: u32 = 8192;
        let image = if image.pixels.width().max(image.pixels.height()) > LIMIT {
            let (region, destination) =
                Region::visible(&image.pixels, rect, viewport, View::default().uv());
            rect = destination;
            match &mut self.cached_region {
                Some((previous, texture)) if *previous == region => texture,
                cache => {
                    &cache
                        .insert((region, Picture::new(region.pixels(&image.pixels, LIMIT))))
                        .1
                }
            }
        } else {
            image
        };
        Some(Card::new(
            self.index,
            rect,
            false,
            String::new(),
            Some(image.clone()),
        ))
    }

    fn wheel(&mut self, dy: f32) -> Option<Action> {
        let overflow = self.view.size(self.original) * self.scale - self.viewport.size();
        if overflow.max_elem() > 0.5 {
            self.wheel_remainder = 0.;
            if overflow.y > 0.5 {
                self.view.offset.y -= dy;
            } else {
                self.view.offset.x -= dy;
            }
            return None;
        }

        let now = Instant::now();
        if self
            .last_page
            .is_some_and(|time| now.duration_since(time) < Duration::from_millis(150))
        {
            return None;
        }
        if self.wheel_remainder * dy < 0. {
            self.wheel_remainder = 0.;
        }
        self.wheel_remainder += dy;
        if self.wheel_remainder.abs() < 60. {
            return None;
        }
        self.wheel_remainder = 0.;
        self.last_page = Some(now);
        Some(if dy > 0. {
            Action::Next
        } else {
            Action::Previous
        })
    }

    pub fn scroll_key(&self, direction: f32, page: bool) -> Action {
        let distance = crate::layout::preview_scroll_step(
            self.viewport.size(),
            self.view.size(self.original) * self.scale,
            page,
        );
        Action::Pan(0., direction * distance)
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
            Original => Change::Mode(Mode::Actual),
            Fit => Change::Mode(Mode::Fit),
            FitWidth => Change::Mode(Mode::Width),
            _ if self.image.is_none() => return None,
            Pan(x, y) => {
                self.wheel_remainder = 0.;
                self.view.offset += vec2(x, y);
                return None;
            }
            Zoom(factor) | ZoomAt(factor, _) if factor.is_finite() && factor > 0. => {
                Change::Zoom(factor)
            }
            ToggleFit(_) => Change::ToggleSize,
            RotateLeft => Change::Left,
            RotateRight => Change::Right,
            FlipH => Change::Horizontal,
            FlipV => Change::Vertical,
            _ => return None,
        };
        if matches!(
            change,
            Change::Left | Change::Right | Change::Horizontal | Change::Vertical
        ) && let Some(old) = self.image.take()
        {
            self.cached_region = None;
            let mut operation = View::default();
            operation.change(change, &mut settings.mode, 1., Vec2::ZERO);
            self.image = Some(Picture::new(oriented(
                std::sync::Arc::unwrap_or_clone(old.pixels),
                &operation,
            )));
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
fn oriented(mut pixels: RgbaImage, view: &View) -> RgbaImage {
    let [a, b, ..] = view.uv();
    if a.x == b.x {
        pixels = if a.x == 0. {
            imageops::rotate90(&pixels)
        } else {
            imageops::rotate270(&pixels)
        };
        if a.x == a.y {
            imageops::flip_horizontal_in_place(&mut pixels);
        }
    } else {
        if a.x == 1. {
            imageops::flip_horizontal_in_place(&mut pixels);
        }
        if a.y == 1. {
            imageops::flip_vertical_in_place(&mut pixels);
        }
    }
    pixels
}
