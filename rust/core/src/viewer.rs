mod commands;
pub use commands::{
    Command, Menu, Navigation, Tool, focus_index, navigate_controls, navigate_focused,
};
mod keys;
mod preview;
#[cfg(test)]
mod tests;

use crate::{
    catalog::{self, Catalog, SortKey, State, name},
    layout::Layout,
    platform::{self, Settings},
    source::{Removal, Source},
    thumbnails::Thumbnails,
    worker::Worker,
};
use emath::{Rect, pos2, vec2};
use image::RgbaImage;
use preview::Preview;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Picture {
    pub id: u64,
    pub pixels: Arc<RgbaImage>,
}

impl AsRef<[u8]> for Picture {
    fn as_ref(&self) -> &[u8] {
        self.pixels.as_raw()
    }
}

impl Picture {
    fn new(pixels: RgbaImage) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            pixels: Arc::new(pixels),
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
    pub image: Option<Picture>,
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
            image,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Open(PathBuf),
    Folder,
    File,
    Recent(usize),
    Sort(SortKey),
    Reverse,
    Theme,
    ClearCache,
    Help,
    Select(usize),
    Preview(usize),
    Scroll(f32),
    Close,
    Next,
    Previous,
    First,
    Last,
    Zoom(f32),
    Pan(f32, f32),
    Fit,
    FitWidth,
    Original,
    ToggleFit,
    RotateLeft,
    RotateRight,
    FlipH,
    FlipV,
    Slideshow,
    Loop,
    Interval(u32),
    Fullscreen,
    TrashSelection,
    RevealSelection,
    Trash,
    Reveal,
    Wheel(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Updates {
    pub gallery: bool,
    pub preview: bool,
}

pub struct Viewer {
    settings: Settings,
    catalog: Catalog,
    layout: Layout,
    viewport: Rect,
    selection: Option<usize>,
    reveal_selection: bool,
    scroll_delta: f32,
    notice: Option<(Instant, String)>,
    thumbs: Thumbnails<Picture>,
    preview: Option<Preview>,
    scanner: Worker,
    decoder: Worker,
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

    fn with_settings(settings: Settings, cache: Option<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            settings,
            catalog: Catalog::default(),
            layout: Layout::default(),
            viewport: Rect::ZERO,
            selection: None,
            reveal_selection: false,
            scroll_delta: 0.,
            notice: None,
            thumbs: Thumbnails::new(cache)?,
            preview: None,
            scanner: Worker::new("scanner")?,
            decoder: Worker::new("preview")?,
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

    pub fn dark(&self) -> bool {
        self.settings.dark.unwrap_or(false)
    }

    pub fn has_preview(&self) -> bool {
        self.preview.is_some()
    }

    pub fn fullscreen(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| p.fullscreen)
    }

    pub fn title(&self, preview: bool) -> String {
        if preview && let Some(p) = &self.preview {
            return p.title(&self.catalog);
        }
        "ImageViewer".into()
    }

    pub fn status(&self, preview: bool) -> String {
        if let Some((_, message)) = &self.notice {
            return message.clone();
        }
        if preview && let Some(p) = &self.preview {
            let s = &self.settings.preview;
            return if p.playing {
                format!("播放中 · {} 秒   {}", s.seconds, p.status)
            } else {
                p.status.clone()
            };
        }
        let count = self.catalog.photos().len();
        match &self.catalog.state {
            State::Welcome => "打开文件夹，或按 Ctrl+O 开始浏览".into(),
            State::Scanning { expected, .. } => format!("正在扫描 · 已加载 {count} / {expected}"),
            State::Failed => "无法读取文件夹".into(),
            State::Ready(_) => {
                let sort = match self.settings.sort.key {
                    SortKey::Name => "文件名",
                    SortKey::Modified => "修改时间",
                    SortKey::Size => "大小",
                };
                let order = if self.settings.sort.descending {
                    "降序"
                } else {
                    "升序"
                };
                let detail = self
                    .selection
                    .and_then(|i| self.catalog.photos().get(i))
                    .map(|p| {
                        format!(
                            "{}  {}×{}  {}",
                            name(&p.path),
                            p.width,
                            p.height,
                            crate::file_size(p.bytes)
                        )
                    })
                    .unwrap_or_else(|| self.catalog.root.display().to_string());
                format!("{count} 张图片   {sort}{order}   {detail}")
            }
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.catalog.state, State::Scanning { .. })
            || self.thumbs.busy()
            || self.notice.is_some()
            || self.preview.as_ref().is_some_and(Preview::busy)
    }

    pub fn tick(&mut self) -> Updates {
        let now = Instant::now();
        let catalog = self.catalog.update();
        let mut changed = Updates {
            gallery: catalog | self.thumbs.receive(Picture::new),
            preview: catalog && self.has_preview(),
        };
        if self
            .notice
            .as_ref()
            .is_some_and(|(t, _)| t.elapsed() >= Duration::from_secs(3))
        {
            self.notice = None;
            changed = Updates {
                gallery: true,
                preview: true,
            };
        }
        if let Some(p) = &mut self.preview {
            changed.preview |= p.tick(now);
            if p.due(&self.settings.preview) {
                let n = p.source.count(&self.catalog);
                if p.index + 1 < n {
                    let next = p.index + 1;
                    self.navigate(next);
                } else if self.settings.preview.looping {
                    self.navigate(0);
                } else {
                    p.playing = false;
                }
                changed = Updates {
                    gallery: true,
                    preview: true,
                };
            }
        }
        changed
    }

    pub fn gallery(&mut self, width: f32, height: f32) -> Vec<Card> {
        let photos = self.catalog.photos();
        let size = vec2(width.max(1.), height.max(1.));
        let viewport = Rect::from_min_size(self.viewport.min, size);
        let anchor =
            (!self.reveal_selection && self.viewport.is_positive() && self.viewport != viewport)
                .then(|| self.layout.anchor(self.viewport, self.selection))
                .flatten();
        self.layout.update(photos, size.x);
        let mut scroll = self.viewport.top();
        if std::mem::take(&mut self.reveal_selection)
            && let Some(i) = self.selection
        {
            scroll = self.layout.reveal(i, viewport);
        } else if let Some(a) = anchor {
            scroll = a.offset(&self.layout, size.y);
        }
        scroll += std::mem::take(&mut self.scroll_delta);
        scroll = scroll.clamp(0., (self.layout.height - size.y).max(0.));
        self.viewport = Rect::from_min_size(pos2(0., scroll), size);
        if self
            .selection
            .is_some_and(|i| !self.layout.cards[i].intersect(self.viewport).is_positive())
        {
            self.selection = None;
        }
        let visible: Vec<_> = self.layout.visible(self.viewport).collect();
        self.thumbs
            .request(photos, &visible, self.layout.width, 8192, || {});
        visible
            .into_iter()
            .map(|i| {
                let photo = &photos[i];
                let image = self.thumbs.tile(photo).and_then(|t| t.texture.clone());
                let bounds = self.layout.cards[i].translate(vec2(0., -scroll));
                Card::new(
                    i,
                    bounds,
                    self.selection == Some(i),
                    name(&photo.path).into_owned(),
                    image,
                )
            })
            .collect()
    }

    pub fn preview(&mut self, width: f32, height: f32) -> Option<Card> {
        self.preview.as_mut()?.card(
            vec2(width.max(1.), height.max(1.)),
            self.settings.preview.mode,
        )
    }

    fn scan(&mut self, path: PathBuf) {
        if let Some(p) = &mut self.preview {
            p.source.detach(std::mem::take(&mut self.catalog));
        }
        self.selection = None;
        self.viewport = Rect::ZERO;
        self.reveal_selection = false;
        self.scroll_delta = 0.;
        self.layout = Layout::default();
        self.thumbs.reset();
        let root = path.clone();
        let sort = self.settings.sort;
        let stream = self.scanner.start(
            || {},
            move |stop, send| catalog::scan(&root, sort, stop, send),
        );
        self.catalog = Catalog::new(path, stream);
    }

    fn open(&mut self, path: PathBuf) {
        if path.is_dir() {
            self.settings.remember(&path, true);
            self.scan(path);
        } else if path.is_file() {
            self.settings.remember(&path, false);
            if let Some(i) = self.catalog.index(&path) {
                self.show(Source::Gallery, i);
            } else {
                self.show(Source::Single(path), 0);
            }
        } else {
            self.notify("路径不存在，请检查后重试");
        }
    }

    fn select(&mut self, i: usize) {
        if i >= self.catalog.photos().len() {
            return;
        }
        self.selection = Some(i);
        self.reveal_selection = true;
        self.scroll_delta = 0.;
    }

    fn show(&mut self, source: Source, i: usize) {
        if i >= source.count(&self.catalog) {
            return;
        }
        if let Some(index) = source.gallery_index(&self.catalog, i) {
            self.select(index);
        }
        let mut next = Preview::new(source, i, &self.catalog, &self.decoder);
        if let Some(p) = &self.preview {
            next.fullscreen = p.fullscreen;
            next.playing = p.playing;
            next.last_page = p.last_page;
        }
        self.preview = Some(next);
    }

    fn navigate(&mut self, i: usize) {
        if let Some(p) = &mut self.preview
            && i < p.source.count(&self.catalog)
        {
            let source = std::mem::replace(&mut p.source, Source::Gallery);
            self.show(source, i);
        }
    }

    fn remove(&mut self, path: &Path) {
        self.settings.images.retain(|p| p != path);
        let removed = self.catalog.remove(path);
        if let Some(i) = removed {
            self.layout = Layout::default();
            if self.selection == Some(i) {
                self.selection = None;
                if let Some(last) = self.catalog.photos().len().checked_sub(1) {
                    self.select(i.min(last));
                }
            } else if let Some(s) = &mut self.selection
                && *s > i
            {
                *s -= 1;
            }
        }
        let Some(p) = &mut self.preview else { return };
        match p.source.removed(&self.catalog, removed, path, &mut p.index) {
            Removal::Keep => {}
            Removal::Close => self.preview = None,
            Removal::Navigate(i) => self.navigate(i),
        }
    }

    fn notify(&mut self, message: impl Into<String>) {
        self.notice = Some((Instant::now(), message.into()));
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
        match action {
            Open(p) => self.open(p),
            Folder | File => {
                let mut dialog = rfd::FileDialog::new();
                if self.settings.last_dir.is_dir() {
                    dialog = dialog.set_directory(&self.settings.last_dir);
                }
                let path = if matches!(action, Folder) {
                    dialog.set_title("打开文件夹").pick_folder()
                } else {
                    dialog
                        .set_title("打开图片")
                        .add_filter("图片", catalog::FORMATS)
                        .pick_file()
                };
                if let Some(p) = path {
                    self.open(p);
                }
            }
            Recent(i) => {
                let path = self.settings.recent().nth(i).cloned();
                if let Some(p) = path {
                    self.open(p);
                } else {
                    self.notify("没有最近打开的记录");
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
                    self.scan(self.catalog.root.clone());
                }
            }
            Theme => self.settings.dark = Some(!self.dark()),
            ClearCache => {
                self.thumbs.clear();
                self.notify("已清理缩略图缓存");
            }
            Help => {
                rfd::MessageDialog::new()
                    .set_title("快捷键")
                    .set_description(keys::HELP)
                    .show();
            }
            Select(i) => {
                if i < self.catalog.photos().len() {
                    self.selection = Some(i);
                    self.reveal_selection = false;
                }
            }
            Preview(i) => self.show(Source::Gallery, i),
            Scroll(dy) => self.scroll_delta += dy,
            Close => self.preview = None,
            Next | Previous | First | Last => {
                if let Some(p) = &self.preview {
                    let i = match action {
                        Next => p.index + 1,
                        Previous => p.index.saturating_sub(1),
                        First => 0,
                        _ => p.source.count(&self.catalog) - 1,
                    };
                    if p.index != i {
                        self.navigate(i);
                    }
                }
            }
            Loop => {
                self.settings.preview.looping = !self.settings.preview.looping;
                self.notify(if self.settings.preview.looping {
                    "循环播放"
                } else {
                    "播放到末张停止"
                });
            }
            Interval(seconds) => {
                self.settings.preview.seconds = seconds.clamp(1, 60);
                self.notify(format!("播放间隔 {} 秒", self.settings.preview.seconds));
            }
            Reveal | RevealSelection => {
                if let Some(path) = self.current(matches!(action, Reveal)) {
                    platform::reveal(path.into());
                }
            }
            Trash | TrashSelection => {
                if let Some(path) = self.current(matches!(action, Trash)).map(Path::to_owned)
                    && rfd::MessageDialog::new()
                        .set_title("移到回收站")
                        .set_description(format!("确认将 “{}” 移到回收站吗？", path.display()))
                        .set_buttons(rfd::MessageButtons::YesNo)
                        .show()
                        == rfd::MessageDialogResult::Yes
                {
                    match platform::trash(&path) {
                        Ok(()) => self.remove(&path),
                        Err(e) => self.notify(format!("无法移到回收站，{e}")),
                    }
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
