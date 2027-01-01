mod commands;
pub use commands::{
    Command, Controls, Menu, Navigation, PreviewControls, Tool, focus_index, navigate_controls,
    navigate_focused,
};
mod dialog;
pub use dialog::Dialog;
mod keys;
pub use keys::{help_shortcut, preview_shortcut};
mod preview;
mod scroll;
pub use scroll::{GalleryDrag, GalleryScroll, PageWheel};
pub mod shortcuts;
#[cfg(test)]
mod tests;

use crate::{
    catalog::{self, Catalog, SortKey, State, name},
    layout::{Layout, SelectionScroll},
    media::{PreviewDecoder, PreviewTarget},
    platform::{self, Settings},
    source::{Removal, Source},
    thumbnails::{GalleryLoad, Thumbnails},
    worker::Worker,
};
use emath::{Rect, pos2, vec2};
use image::RgbaImage;
use preview::Preview;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Picture {
    pub id: u64,
    /// 原始像素可能覆盖更多行。绘制时通过 AsRef 读取当前区域。
    pub pixels: Arc<RgbaImage>,
    pub still: bool,
    rows: std::ops::Range<u32>,
}

impl AsRef<[u8]> for Picture {
    fn as_ref(&self) -> &[u8] {
        let stride = self.pixels.width() as usize * 4;
        &self.pixels.as_raw()[self.rows.start as usize * stride..self.rows.end as usize * stride]
    }
}

impl Picture {
    pub fn height(&self) -> u32 {
        self.rows.end - self.rows.start
    }

    fn thumbnail(pixels: Arc<RgbaImage>) -> Self {
        let height = pixels
            .width()
            .saturating_mul(crate::layout::MAX_ASPECT as u32);
        if pixels.height() > height {
            Self::new(
                image::imageops::crop_imm(pixels.as_ref(), 0, 0, pixels.width(), height).to_image(),
            )
        } else {
            Self::new(pixels)
        }
    }

    fn new(pixels: impl Into<Arc<RgbaImage>>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let pixels = pixels.into();
        Self {
            rows: 0..pixels.height(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            pixels,
            still: false,
        }
    }
}

#[derive(Clone)]
pub struct Card {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub selected: bool,
    pub name: String,
    pub path: String,
    pub placeholder: &'static str,
    pub image: Option<Picture>,
    pub band: Option<crate::media::Band>,
}

impl Card {
    fn new(index: usize, rect: Rect, selected: bool, name: String, image: Option<Picture>) -> Self {
        Self {
            index,
            x: rect.left(),
            y: rect.top(),
            w: rect.width(),
            h: rect.height(),
            selected,
            name,
            path: String::new(),
            placeholder: "",
            image,
            band: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(PathBuf),
    Choose,
    Pick(crate::picker::Pick),
    Recent(usize),
    Sort(SortKey),
    Reverse,
    SetTheme(crate::theme::Theme),
    ClearCache,
    Help(bool),
    Respond(bool),
    Select(Option<usize>),
    SelectContext(usize),
    PreviewPath(PathBuf),
    RevealPath(PathBuf),
    TrashPath(PathBuf),
    Preview(usize),
    Scroll(f32),
    ScrollTo(f32),
    ScrollPreview { up: bool, page: bool },
    Close,
    Next,
    Previous,
    First,
    Last,
    Zoom(f32),
    ZoomAt(f32, [f32; 2]),
    Pan(f32, f32),
    Fit,
    FitWidth,
    Original,
    ToggleFit([f32; 2]),
    RotateLeft,
    RotateRight,
    FlipH,
    FlipV,
    Slideshow,
    Loop,
    Interval(u32),
    CustomInterval,
    Fullscreen,
    TrashSelection,
    Trash,
    Reveal,
    Wheel(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Updates {
    pub gallery: bool,
    pub preview: bool,
}

pub struct Notice {
    pub text: String,
    pub until: Instant,
}

impl Notice {
    fn new(text: impl Into<String>, seconds: u64) -> Self {
        Self {
            text: text.into(),
            until: Instant::now() + Duration::from_secs(seconds),
        }
    }

    pub fn feedback(text: impl Into<String>) -> Self {
        Self::new(text, 2)
    }

    pub fn cache_cleared() -> Self {
        Self::new("已清空缓存", 3)
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::new(text, 4)
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Viewer {
    system_theme: Option<crate::theme::SystemTheme>,
    wake: Wake,
    gallery_wake: Arc<Mutex<Option<Wake>>>,
    settings: Settings,
    dialog: Option<Dialog>,
    catalog: Catalog,
    layout: Layout,
    viewport: Rect,
    selection: Option<usize>,
    prefetch_selection: bool,
    selection_due: Option<Instant>,
    menu_target: Option<usize>,
    selection_scroll: Option<SelectionScroll>,
    scroll_delta: f32,
    notice: Option<Notice>,
    thumbs: Thumbnails<Picture>,
    preview: Option<Preview>,
    scanner: Worker,
    decoder: PreviewDecoder,
}

impl Viewer {
    pub fn new() -> io::Result<Self> {
        let path = crate::startup_path();
        let mut viewer = Self::with_settings(Settings::load(), platform::cache_dir())?;
        if let Some(path) = path {
            viewer.open(path);
        }
        Ok(viewer)
    }

    pub(crate) fn with_settings(settings: Settings, cache: Option<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            system_theme: None,
            wake: Arc::new(|| {}),
            gallery_wake: Default::default(),
            settings,
            dialog: None,
            catalog: Catalog::default(),
            layout: Layout::default(),
            viewport: Rect::ZERO,
            selection: None,
            prefetch_selection: false,
            selection_due: None,
            menu_target: None,
            selection_scroll: None,
            scroll_delta: 0.,
            notice: None,
            thumbs: Thumbnails::new(cache)?,
            preview: None,
            scanner: Worker::new("scanner")?,
            decoder: PreviewDecoder::new()?,
        })
    }

    pub fn geometry(&mut self, preview: bool) -> &mut platform::Geometry {
        if preview {
            &mut self.settings.preview_window
        } else {
            &mut self.settings.gallery_window
        }
    }

    pub fn save(&self) {
        if let Err(e) = self.settings.save() {
            eprintln!("无法保存设置，{e}");
        }
    }

    pub fn watch_updates(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.watch_workers(wake);
        let notify = self.wake.clone();
        self.system_theme = Some(crate::theme::SystemTheme::watch(move || notify()));
    }

    fn watch_workers(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake = Arc::new(wake);
        *self.gallery_wake.lock().unwrap() = Some(self.wake.clone());
    }

    fn wake_gallery_once(&self) -> impl Fn() + Send + Sync + use<> {
        let pending = self.gallery_wake.clone();
        move || {
            let wake = pending.lock().unwrap().take();
            if let Some(wake) = wake {
                wake();
            }
        }
    }

    pub fn update_theme(&mut self) -> bool {
        self.system_theme
            .as_ref()
            .is_some_and(|watch| watch.update(&mut self.settings))
    }

    pub fn theme(&self) -> crate::theme::Theme {
        self.settings.theme()
    }

    pub fn zoom_label(&self) -> String {
        self.preview
            .as_ref()
            .and_then(Preview::zoom_label)
            .unwrap_or_default()
    }

    pub fn welcome(&self) -> Option<&'static str> {
        match self.catalog.state {
            State::Scanning { .. } => None,
            State::Welcome => Some(crate::theme::WELCOME),
            State::Ready(_) if self.catalog.photos().is_empty() => Some("此文件夹没有可读取的图片"),
            State::Failed => Some("无法读取此文件夹"),
            _ => None,
        }
    }

    pub fn has_preview(&self) -> bool {
        self.preview.is_some()
    }

    pub fn take_preview_focus(&mut self) -> bool {
        self.preview
            .as_mut()
            .is_some_and(|p| std::mem::take(&mut p.focus_requested))
    }

    pub fn fullscreen(&self) -> bool {
        self.has_preview() && self.settings.preview_window.fullscreen
    }

    pub fn title(&self, preview: bool) -> String {
        if preview && let Some(p) = &self.preview {
            return p.title(&self.catalog);
        }
        "ImageViewer".into()
    }

    pub fn status(&self, preview: bool) -> String {
        let notice = if preview {
            self.preview.as_ref().and_then(|p| p.notice.as_ref())
        } else {
            self.notice.as_ref()
        };
        if let Some(notice) = notice {
            return notice.text.clone();
        }
        if preview && let Some(p) = &self.preview {
            let status = p.status(&self.catalog);
            let s = &self.settings.preview;
            return if p.playing {
                format!("播放中 · {} 秒   {status}", s.seconds)
            } else {
                status
            };
        }
        let count = self.catalog.photos().len();
        let folder = name(&self.catalog.root);
        match &self.catalog.state {
            State::Welcome => "按 Ctrl+O 打开图片或文件夹".into(),
            State::Scanning { .. } => format!("{folder} · 正在读取图片信息… {count} 张"),
            State::Failed => "无法读取文件夹".into(),
            State::Ready(_) if count == 0 => format!("{folder} · 此文件夹没有可读取的图片"),
            State::Ready(_) => format!("{folder} · {count} 张图片"),
        }
    }

    pub fn scan_progress(&self) -> Option<f32> {
        match self.catalog.state {
            State::Scanning { expected: 0, .. } => Some(0.),
            State::Scanning { expected, .. } => {
                Some((self.catalog.photos().len() as f32 / expected as f32).min(1.))
            }
            _ => None,
        }
    }

    pub fn status_tip(&self, preview: bool) -> String {
        if !preview && let State::Ready(elapsed) = self.catalog.state {
            let folder = name(&self.catalog.root);
            return format!("{folder}\n扫描耗时 {:.2} 秒", elapsed.as_secs_f32());
        }
        self.status(preview)
    }

    pub fn copied_path(&mut self, preview: bool) {
        self.notify(preview, "已复制图片路径");
    }

    pub fn preview_message(&self) -> String {
        self.preview
            .as_ref()
            .map_or_else(String::new, Preview::message)
    }

    pub fn set_preview_pointer(&mut self, point: Option<[f32; 2]>) {
        if let Some(p) = &mut self.preview {
            p.pointer = point;
        }
    }

    pub fn status_detail(&self, preview: bool) -> String {
        if preview {
            return self.zoom_label();
        }
        self.catalog.selection_detail(self.selection)
    }

    pub fn enable_selection_prefetch(&mut self) {
        self.prefetch_selection = true;
    }

    pub fn busy(&self) -> bool {
        matches!(self.catalog.state, State::Scanning { .. })
            || self.selection_due.is_some()
            || self.thumbs.busy()
            || self
                .dialog()
                .and_then(Dialog::picker)
                .is_some_and(crate::picker::Picker::busy)
            || self.notice.is_some()
            || self.preview.as_ref().is_some_and(Preview::busy)
    }

    pub fn tick(&mut self, preview_menu_open: bool) -> Updates {
        let mut changed = self.tick_at(Instant::now(), preview_menu_open);
        if self.update_theme() {
            changed.gallery = true;
            changed.preview = true;
        }
        changed
    }

    fn tick_at(&mut self, now: Instant, preview_menu_open: bool) -> Updates {
        *self.gallery_wake.lock().unwrap() = Some(self.wake.clone());
        let catalog = self.catalog.update();
        if self
            .selection_due
            .take_if(|deadline| now >= *deadline)
            .is_some()
            && self.dialog.is_none()
            && let Some(i) = self.selection
        {
            self.prepare_selection(i);
        }
        let mut changed = Updates {
            gallery: catalog | self.thumbs.receive(Picture::thumbnail),
            preview: catalog && self.has_preview(),
        };
        changed.gallery |= self.poll_picker();
        if self.notice.as_ref().is_some_and(|n| now >= n.until) {
            self.notice = None;
            changed = Updates {
                gallery: true,
                preview: true,
            };
        }
        if let Some(p) = &mut self.preview {
            changed.preview |= p.tick(now, &self.catalog, &self.thumbs);
            if self.dialog.is_none() && p.due(now, &self.settings.preview, preview_menu_open) {
                let n = p.source.count(&self.catalog);
                if p.index + 1 < n {
                    let next = p.index + 1;
                    self.navigate(next);
                } else if !self.settings.preview.looping {
                    p.playing = false;
                } else if n == 1 {
                    p.restart_slide(now);
                    return changed;
                } else {
                    self.navigate(0);
                }
                changed = Updates {
                    gallery: true,
                    preview: true,
                };
            }
        }
        changed
    }

    fn preview_target(&self) -> PreviewTarget {
        if self.settings.preview.mode == crate::view::Mode::Fit {
            PreviewTarget::Fit
        } else {
            PreviewTarget::Limit(u32::MAX)
        }
    }

    fn prepare_selection(&mut self, index: usize) {
        let Some(photo) = self.catalog.photos().get(index) else {
            return;
        };
        if !self.has_preview() {
            self.decoder
                .prefetch_selection(&photo.path, self.preview_target());
            return;
        }
        // 预览遮住图库时，翻图停稳后只准备返回位置的可见行，不改变实际滚动位置。
        if matches!(self.selection_scroll, Some(SelectionScroll::Center))
            && self.layout.cards.len() == self.catalog.photos().len()
            && self.viewport.is_positive()
        {
            let y = SelectionScroll::Center.offset(&self.layout, index, self.viewport);
            let top = y.clamp(0., (self.layout.height - self.viewport.height()).max(0.));
            let viewport = Rect::from_min_size(pos2(0., top), self.viewport.size());
            self.request_gallery(viewport, false);
        }
    }

    fn request_gallery(
        &mut self,
        viewport: Rect,
        prefetch: bool,
    ) -> Vec<(usize, std::ops::Range<f32>)> {
        let photos = self.catalog.photos();
        let visible: Vec<_> = self
            .layout
            .visible(viewport)
            .map(|i| {
                let rect = self.layout.cards[i];
                let fraction = |y: f32| ((y - rect.top()) / rect.height()).clamp(0., 1.);
                (i, fraction(viewport.top())..fraction(viewport.bottom()))
            })
            .collect();
        let wake = self.wake_gallery_once();
        let tile_width = self.layout.width;
        self.thumbs.request_regions(
            photos,
            visible.iter().cloned(),
            if prefetch {
                GalleryLoad::Visible(self.layout.prefetch(viewport))
            } else {
                GalleryLoad::Covered
            },
            tile_width,
            8192,
            wake,
        );
        visible
    }

    pub fn gallery(&mut self, width: f32, height: f32) -> Vec<Card> {
        let size = vec2((width - crate::layout::SCROLLBAR).max(1.), height.max(1.));
        let viewport =
            self.layout
                .reflow(self.catalog.photos(), self.viewport, size, self.selection);
        let mut scroll = viewport.top();
        if let (Some(mode), Some(i)) = (self.selection_scroll.take(), self.selection) {
            scroll = mode.offset(&self.layout, i, viewport);
        }
        scroll += std::mem::take(&mut self.scroll_delta);
        scroll = scroll.clamp(0., (self.layout.height - size.y).max(0.));
        self.viewport = Rect::from_min_size(pos2(0., scroll), size);
        if self
            .selection
            .is_some_and(|i| !self.layout.cards[i].intersect(self.viewport).is_positive())
        {
            self.set_selection(None, None);
        }
        let visible = self.request_gallery(self.viewport, true);
        let photos = self.catalog.photos();
        visible
            .into_iter()
            .map(|(i, _)| {
                let photo = &photos[i];
                let tile = self.thumbs.tile(photo);
                let image = tile.and_then(|t| t.texture.clone());
                let bounds = self.layout.cards[i].translate(vec2(0., -scroll));
                let mut card = Card::new(
                    i,
                    bounds,
                    self.selection == Some(i),
                    name(&photo.path).into_owned(),
                    image,
                );
                card.band = tile.and_then(|t| t.band);
                card.path = photo.path.to_string_lossy().into_owned();
                if card.image.is_none() {
                    card.placeholder = if tile.is_some() {
                        "无法读取"
                    } else {
                        "正在加载…"
                    };
                }
                card
            })
            .collect()
    }

    /// 在绘制空画面之前尝试接收首帧，不推进动画或幻灯片。
    pub fn poll_preview(&mut self) -> bool {
        self.preview.as_mut().is_some_and(Preview::poll_first_frame)
    }

    /// 只返回已就绪的预览帧。加载期间不提供可缩放、旋转的原图。
    pub fn preview(&mut self, width: f32, height: f32) -> Option<Card> {
        let viewport = Rect::from_min_size(pos2(0., 0.), vec2(width.max(1.), height.max(1.)));
        let preview = self.preview.as_mut()?;
        preview.card(
            viewport,
            self.settings.preview.mode,
            |source, index, target| {
                let wake = self.wake.clone();
                self.decoder
                    .start_for(source.path(&self.catalog, index), None, target, move || {
                        wake()
                    })
            },
        )
    }

    /// 翻图时短暂保留上一帧，适应窗口模式优先显示目标图片的缩略图。
    pub fn preview_or_thumbnail(&mut self, width: f32, height: f32) -> Option<Card> {
        self.preview(width, height).or_else(|| {
            self.preview
                .as_mut()?
                .loading_card(self.settings.preview.mode)
        })
    }

    fn scan(&mut self, path: PathBuf) {
        if let Some(p) = &mut self.preview {
            p.last_frame = None;
            p.source.detach(std::mem::take(&mut self.catalog));
        }
        self.set_selection(None, None);
        self.menu_target = None;
        self.viewport = Rect::ZERO;
        self.scroll_delta = 0.;
        self.layout = Layout::default();
        self.thumbs.reset();
        let root = path.clone();
        let sort = self.settings.sort;
        let stream = self
            .scanner
            .start(self.wake_gallery_once(), move |stop, send| {
                catalog::scan(&root, sort, stop, send)
            });
        self.catalog = Catalog::new(path, stream);
    }

    fn open(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.settings.remember(&path, true);
            self.scan(path);
        } else if path.is_file() {
            self.settings.remember(&path, false);
            if let Some(i) = self.catalog.index(&path) {
                self.show(Source::Gallery, i, true);
            } else {
                self.show(Source::Single(path), 0, true);
            }
        } else {
            self.notice = Some(Notice::error("路径不存在，请检查后重试"));
        }
    }

    fn set_selection(&mut self, target: Option<usize>, scroll: Option<SelectionScroll>) {
        if target != self.selection {
            self.selection = target;
            self.selection_due = None;
            self.decoder.cancel_selection();
        }
        self.selection_scroll = scroll;
        if self.selection_scroll.is_some() {
            self.scroll_delta = 0.;
        }
    }

    fn user_select(&mut self, target: Option<usize>, scroll: Option<SelectionScroll>) {
        let changed = target != self.selection;
        self.set_selection(target, scroll);
        if changed && self.prefetch_selection && !self.has_preview() && target.is_some() {
            self.selection_due = Some(Instant::now() + Duration::from_millis(40));
        }
    }

    fn show(&mut self, source: Source, i: usize, activate: bool) {
        if i >= source.count(&self.catalog) {
            return;
        }
        if let Some(index) = source.gallery_index(&self.catalog, i) {
            // 长图中心在屏外时保留当前阅读位置，避免重新加载另一段缩略图。
            let keep_position = self.selection == Some(index)
                && self.layout.cards.get(index).is_some_and(|card| {
                    card.height() > self.viewport.height()
                        && card.intersects(self.viewport)
                        && !self.viewport.contains(card.center())
                });
            if !keep_position {
                self.set_selection(Some(index), Some(SelectionScroll::Center));
            }
        } else {
            self.decoder.cancel_selection();
        }
        let previous = self.preview.as_ref().filter(|_| !activate).map(|p| p.index);
        let adjacent = source.adjacent(&self.catalog, previous, i);
        let wake = self.wake.clone();
        let target = self.preview_target();
        let frames =
            self.decoder
                .start_for(source.path(&self.catalog, i), adjacent, target, move || {
                    wake()
                });
        // 连续翻图时推迟后台加载，停稳后尽早准备返回图库所需的可见行。
        self.selection_due = (self.prefetch_selection
            && matches!(self.selection_scroll, Some(SelectionScroll::Center)))
        .then(|| Instant::now() + Duration::from_millis(120));
        self.decoder.release_selection();
        let mut next = Preview::new(source, i, frames);
        if let Some(p) = &mut self.preview {
            next.continue_from(p, activate);
        }
        self.preview = Some(next);
    }

    fn navigate(&mut self, i: usize) {
        if let Some(p) = &mut self.preview
            && i < p.source.count(&self.catalog)
        {
            let source = std::mem::replace(&mut p.source, Source::Gallery);
            self.show(source, i, false);
        }
    }

    fn remove(&mut self, path: &Path) {
        self.settings.images.retain(|p| p != path);
        let removed = self.catalog.remove(path);
        if let Some(i) = removed {
            self.menu_target = None;
            self.layout.removed(i, self.viewport, self.selection);
            if self.selection == Some(i) {
                self.set_selection(None, None);
                if let Some(last) = self.catalog.photos().len().checked_sub(1) {
                    self.set_selection(Some(i.min(last)), Some(SelectionScroll::Reveal));
                }
            } else if let Some(s) = &mut self.selection
                && *s > i
            {
                *s -= 1;
            }
        }
        let Some(p) = &mut self.preview else { return };
        p.last_frame = None;
        match p.source.removed(&self.catalog, removed, path, &mut p.index) {
            Removal::Keep => {}
            Removal::Close => {
                self.preview = None;
                self.decoder.clear();
            }
            Removal::Navigate(i) => self.navigate(i),
        }
    }

    fn notify(&mut self, preview: bool, message: impl Into<String>) {
        let notice = Some(Notice::feedback(message));
        if preview && let Some(p) = &mut self.preview {
            p.notice = notice;
        } else {
            self.notice = notice;
        }
    }

    pub fn current(&self, preview: bool) -> Option<&Path> {
        if preview {
            let p = self.preview.as_ref()?;
            return Some(p.source.path(&self.catalog, p.index));
        }
        Some(&self.catalog.photos().get(self.selection?)?.path)
    }

    pub fn dispatch(&mut self, action: Action) {
        use Action::*;
        if self.dialog.is_some() && !matches!(action, Respond(_) | Pick(_) | Close) {
            return;
        }
        match action {
            Open(p) => self.open(p),
            Choose => match crate::picker::Picker::new(&self.settings.last_dir) {
                Ok(picker) => self.dialog = Some(Dialog::choose(picker)),
                Err(e) => self.notify(false, format!("无法打开选择窗口，{e}")),
            },
            Pick(input) => self.pick(input),
            Recent(i) => {
                self.settings.prune();
                let path = self.settings.recent().nth(i).cloned();
                if let Some(p) = path {
                    self.open(p);
                } else {
                    self.notice = Some(Notice::new("没有最近打开的记录", 3));
                }
            }
            Sort(_) | Reverse => {
                let sort = &mut self.settings.sort;
                if let Sort(key) = action {
                    if sort.key == key {
                        return;
                    }
                    sort.key = key;
                } else {
                    sort.descending = !sort.descending;
                }
                if !self.catalog.root.as_os_str().is_empty() {
                    match self.settings.rescan_folder(&self.catalog.root) {
                        Ok(()) => self.scan(self.catalog.root.clone()),
                        Err(message) => self.notice = Some(Notice::error(message)),
                    }
                }
            }
            SetTheme(theme) => self.settings.set_theme(theme),
            ClearCache => {
                if let Some(p) = &mut self.preview {
                    p.last_frame = None;
                }
                self.thumbs.clear();
                self.selection_due = None;
                self.decoder.clear();
                self.notice = Some(Notice::cache_cleared());
            }
            Help(preview) => self.dialog = Some(Dialog::help(preview)),
            Respond(alternate) => self.respond(alternate),
            Select(target) => {
                if target.is_none_or(|i| i < self.catalog.photos().len()) {
                    self.user_select(target, None);
                }
            }
            Preview(i) => self.show(Source::Gallery, i, true),
            SelectContext(i) => {
                self.menu_target = (i < self.catalog.photos().len()).then_some(i);
                self.dispatch(Select(self.menu_target));
            }
            PreviewPath(path) => {
                if let Some(i) = self.catalog.index(&path) {
                    self.dispatch(Preview(i));
                }
            }
            RevealPath(path) => platform::reveal(path),
            TrashPath(path) => {
                if let Some(i) = self.catalog.index(&path) {
                    self.set_selection(Some(i), Some(SelectionScroll::Reveal));
                    self.dialog = Some(Dialog::trash(false, path));
                }
            }
            Scroll(dy) => self.scroll_delta += dy,
            ScrollTo(y) if y.is_finite() => {
                self.selection_scroll = None;
                self.scroll_delta = y - self.viewport.top();
            }
            Fullscreen if self.has_preview() => {
                let window = &mut self.settings.preview_window;
                window.fullscreen = !window.fullscreen;
            }
            Close => {
                self.selection_due = None;
                if self.dialog.as_ref().is_some_and(|d| d.preview) {
                    self.dialog = None;
                }
                self.preview = None;
                self.decoder.clear();
            }
            Next | Previous | First | Last => {
                if let Some(p) = &mut self.preview {
                    let i = p.index;
                    let last = p.source.count(&self.catalog) - 1;
                    match action {
                        Next if i == last => self.notify(true, "已经是最后一张"),
                        Previous if i == 0 => self.notify(true, "已经是第一张"),
                        Next => self.navigate(i + 1),
                        Previous => self.navigate(i - 1),
                        First => self.navigate(0),
                        _ => self.navigate(last),
                    }
                }
            }
            Loop => {
                self.settings.preview.looping = !self.settings.preview.looping;
                self.notify(
                    true,
                    if self.settings.preview.looping {
                        "循环播放"
                    } else {
                        "播放到末张停止"
                    },
                );
            }
            CustomInterval => self.dialog = Some(Dialog::interval(self.settings.preview.seconds)),
            Interval(seconds) => {
                self.settings.preview.seconds = f64::from(seconds.clamp(1, 60));
                if let Some(p) = &mut self.preview {
                    p.restart_slide(Instant::now());
                }
                self.notify(
                    true,
                    format!("播放间隔 {} 秒", self.settings.preview.seconds),
                );
            }
            Reveal => {
                if let Some(path) = self.current(true) {
                    platform::reveal(path.into());
                }
            }
            Trash | TrashSelection => {
                let preview = matches!(action, Trash);
                if let Some(path) = self.current(preview) {
                    self.dialog = Some(Dialog::trash(preview, path.to_owned()));
                }
            }
            other => {
                if let Some(p) = &mut self.preview
                    && let Some(action) = p.input(other, &mut self.settings.preview)
                {
                    self.dispatch(action);
                }
            }
        }
    }
}
