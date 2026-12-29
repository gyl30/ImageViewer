use imageviewer_core::{source::Removal, viewer::Notice};
#[cfg(target_os = "linux")]
mod accessibility;
mod dialog;
mod gallery;
mod geometry;
mod preview;
mod session;
mod ui;

use catalog::{Catalog, Sort};
use dialog::Dialog;
use eframe::egui::{self, Context, ViewportCommand, ViewportId};
use gallery::Gallery;
use geometry::WindowGeometry;
use imageviewer_core::{catalog, media, platform, worker};
use platform::Settings;
use session::{Session, Source};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use worker::Worker;

fn repaint(ctx: &eframe::egui::Context) -> impl Fn() + Clone + Send + Sync + use<> {
    let ctx = ctx.clone();
    move || ctx.request_repaint_of(eframe::egui::ViewportId::ROOT)
}

enum Action {
    Choose,
    Open(PathBuf),
    Preview(usize),
    Navigate(usize),
    ClosePreview,
    SetTheme(imageviewer_core::theme::Theme),
    PreviewPath(PathBuf),
    CustomInterval,
    SetInterval(f64),
    Help,
    Dismiss,
    Sort(Sort),
    ClearCache,
    Notice(&'static str),
    Copy(PathBuf),
    Reveal(PathBuf),
    Trash(PathBuf),
    ConfirmTrash(PathBuf),
    TrashResult(PathBuf, std::io::Result<()>),
}

struct App {
    system_theme: imageviewer_core::theme::SystemTheme,
    startup_path: Option<PathBuf>,
    settings: Settings,
    catalog: Catalog,
    gallery: Gallery,
    viewer: Option<Session>,
    dialog: Option<(ViewportId, Dialog)>,
    notice: Option<Notice>,
    scanner: Worker,
    decoder: media::PreviewDecoder,
}

fn preview_id() -> ViewportId {
    ViewportId::from_hash_of("preview")
}

impl App {
    fn scan(&mut self, ctx: &Context, root: PathBuf) {
        if let Some(viewer) = &mut self.viewer {
            viewer.view.discard_frame();
            viewer.source.detach(std::mem::take(&mut self.catalog));
        }
        self.gallery.reset();
        let sort = self.settings.sort;
        let dir = root.clone();
        let stream = self.scanner.start(repaint(ctx), move |stop, send| {
            catalog::scan(&dir, sort, stop, send)
        });
        self.catalog = Catalog::new(root, stream);
        self.notice = None;
    }

    fn open(&mut self, ctx: &Context, path: PathBuf) {
        if path.is_dir() {
            self.settings.remember(&path, true);
            self.scan(ctx, path);
        } else if path.is_file() {
            self.settings.remember(&path, false);
            if let Some(i) = self.catalog.index(&path) {
                self.show(ctx, Source::Gallery, i);
            } else {
                self.show(ctx, Source::Single(path), 0);
            }
        } else {
            self.notice = Some(Notice::error("路径不存在，请检查后重试"));
        }
    }

    fn show(&mut self, ctx: &Context, source: Source, index: usize) {
        if matches!(source, Source::Gallery) {
            self.gallery.focus(index);
        }
        if let Some(v) = &mut self.viewer {
            v.source = source;
            v.index = index;
            v.navigate(&self.decoder, ctx, &self.catalog, index);
            ctx.send_viewport_cmd_to(preview_id(), ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(preview_id(), ViewportCommand::Focus);
        } else {
            let window = self
                .settings
                .preview_window
                .builder([1200., 800.])
                .with_fullscreen(self.settings.preview_window.fullscreen)
                .with_min_inner_size([440., 260.])
                .with_active(true);
            self.viewer = Some(Session::new(
                &self.decoder,
                ctx,
                &self.catalog,
                source,
                index,
                window,
            ));
        }
    }

    fn navigate(&mut self, ctx: &Context, index: usize) {
        if let Some(viewer) = &mut self.viewer {
            viewer.navigate(&self.decoder, ctx, &self.catalog, index);
            if let Some(i) = viewer.source.gallery_index(&self.catalog, index) {
                self.gallery.focus(i);
            }
        }
    }

    fn remove(&mut self, ctx: &Context, path: &Path) {
        self.settings.images.retain(|p| p != path);
        let removed = self.catalog.remove(path);
        if let Some(index) = removed {
            self.gallery.removed(index, self.catalog.photos().len());
        }
        let Some(viewer) = &mut self.viewer else {
            return;
        };
        viewer.view.discard_frame();
        match viewer
            .source
            .removed(&self.catalog, removed, path, &mut viewer.index)
        {
            Removal::Keep => {}
            Removal::Close => {
                self.viewer = None;
                self.decoder.clear();
            }
            Removal::Navigate(i) => self.navigate(ctx, i),
        }
    }

    fn dispatch(&mut self, ctx: &Context, owner: ViewportId, action: Action) {
        match action {
            Action::Choose => {
                self.dialog = Some((owner, Dialog::picker(&self.settings.last_dir)));
            }
            Action::Open(path) => {
                self.dialog = None;
                self.open(ctx, path);
            }
            Action::Sort(sort) => {
                self.settings.sort = sort;
                if !self.catalog.root.as_os_str().is_empty() {
                    match self.settings.rescan_folder(&self.catalog.root) {
                        Ok(()) => self.scan(ctx, self.catalog.root.clone()),
                        Err(message) => self.notice = Some(Notice::error(message)),
                    }
                }
            }
            Action::ClearCache => {
                self.gallery.clear_cache();
                self.decoder.clear();
                if let Some(viewer) = &mut self.viewer {
                    viewer.view.clear_cache();
                }
                self.notice = Some(Notice::cache_cleared());
            }
            Action::Copy(path) => {
                ctx.copy_text(path.display().to_string());
                self.notice = Some(Notice::feedback("已复制图片路径"));
            }
            Action::Notice(message) => {
                self.dialog = None;
                self.notice = Some(Notice::error(message));
            }
            Action::Preview(index) => self.show(ctx, Source::Gallery, index),
            Action::Navigate(index) => self.navigate(ctx, index),
            Action::ClosePreview => {
                self.viewer = None;
                self.decoder.clear();
                if let Some((id, dialog)) = &mut self.dialog
                    && *id == owner
                {
                    if matches!(dialog, Dialog::Moving(_)) {
                        *id = ViewportId::ROOT;
                    } else {
                        self.dialog = None;
                    }
                }
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Action::PreviewPath(path) => {
                if let Some(index) = self.catalog.index(&path) {
                    self.show(ctx, Source::Gallery, index);
                }
            }
            Action::SetTheme(theme) => {
                self.settings.set_theme(theme);
                ui::set_theme(ctx, theme);
            }
            Action::CustomInterval => {
                self.dialog = Some((
                    owner,
                    Dialog::Interval {
                        seconds: self.settings.preview.seconds.to_string(),
                        initial: true,
                    },
                ))
            }
            Action::SetInterval(seconds) => {
                self.settings.preview.seconds = seconds;
                self.dialog = None;
            }
            Action::Help => {
                self.dialog = Some((
                    owner,
                    Dialog::Help {
                        offset: 0.,
                        panel: Default::default(),
                    },
                ))
            }
            Action::Reveal(path) => platform::reveal(path),
            Action::Trash(path) => {
                self.dialog = Some((
                    owner,
                    Dialog::Confirm {
                        path,
                        initial: true,
                    },
                ))
            }
            Action::Dismiss => self.dialog = None,
            Action::ConfirmTrash(path) => {
                self.dialog = Some((owner, Dialog::move_to_trash(ctx, path)))
            }
            Action::TrashResult(path, result) => {
                self.dialog = None;
                match result {
                    Ok(()) => self.remove(ctx, &path),
                    Err(e) => {
                        self.dialog = Some((
                            owner,
                            Dialog::Error(format!(
                                "无法将 “{}” 移到回收站。\n{e}",
                                catalog::name(&path)
                            )),
                        ))
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    fn gallery_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let ctx = ui.ctx().clone();
        self.settings.gallery_window.record_window(&ctx);
        let blocked = self.dialog.is_some();
        let mut action = ui::toolbar(
            ui,
            &mut self.settings,
            blocked,
            self.gallery
                .selected()
                .map(|i| self.catalog.photos()[i].path.as_path()),
        );
        if let Some(notice) = &self.notice {
            let remaining = notice.until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.notice = None;
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        ui::status(
            ui,
            &self.catalog,
            self.gallery.selected(),
            self.notice.as_ref().map(|n| n.text.as_str()),
        );
        let panel = egui::CentralPanel::no_frame()
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                if self.catalog.photos().is_empty() {
                    ui::empty(ui, &self.catalog.state);
                    None
                } else {
                    self.gallery.ui(ui, self.catalog.photos(), blocked)
                }
            });
        action = action.or(panel.inner);
        if !blocked {
            if self.catalog.photos().is_empty() {
                ui::menu::context(&panel.response.interact(egui::Sense::click()), false);
            }
            let controls = imageviewer_core::viewer::Controls {
                settings: &self.settings,
                preview: None,
                selected: self.gallery.menu_target.as_deref(),
            };
            if let Some(cmd) = ui::menu::show(ui, &controls) {
                action = ui::gallery_action(cmd, &self.settings);
            }
        }
        match &mut self.dialog {
            Some((ViewportId::ROOT, dialog)) => dialog.show(&ctx, false),
            Some(_) => None,
            None => action,
        }
    }

    fn preview_ui(&mut self, ctx: &Context) -> Option<Action> {
        let viewer = self.viewer.as_mut()?;
        viewer.update(ctx, &self.catalog, &self.gallery);
        let path = viewer.source.path(&self.catalog, viewer.index);
        let count = viewer.source.count(&self.catalog);
        let window = viewer
            .window
            .clone()
            .with_title(viewer.view.title(path, viewer.index, count));
        ctx.show_viewport_immediate(preview_id(), window, |ui, _| {
            self.settings.preview_window.record_window(ui.ctx());
            if ui.input(|i| i.viewport().close_requested()) {
                return Some(Action::ClosePreview);
            }
            let action = ui::window::frame(ui, |ui| {
                viewer.view.ui(
                    ui,
                    path,
                    viewer.index,
                    count,
                    &mut self.settings,
                    self.dialog.is_some(),
                )
            });
            match &mut self.dialog {
                Some((owner, dialog)) if *owner == preview_id() => dialog.show(ui.ctx(), true),
                Some(_) => None,
                None => action,
            }
        })
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.system_theme.update(&mut self.settings) {
            ui::set_theme(ui.ctx(), self.settings.theme());
            if self.viewer.is_some() {
                ui.ctx().request_repaint_of(preview_id());
            }
        }
        if self.startup_path.is_some() && ui.ctx().cumulative_frame_nr() == 0 {
            ui.ctx().request_repaint();
        } else if let Some(path) = self.startup_path.take() {
            self.open(ui.ctx(), path);
        }
        self.catalog.update();
        if let Some(action) = ui::window::frame(ui, |ui| self.gallery_ui(ui)) {
            self.dispatch(ui.ctx(), ViewportId::ROOT, action);
        }
        #[cfg(target_os = "linux")]
        if let Some(session) = &mut self.viewer {
            session.view.wheel_buttons =
                platform::x11::window_id(_frame).is_some() && platform::x11::wheel_buttons_only();
        }
        if let Some(action) = self.preview_ui(ui.ctx()) {
            self.dispatch(ui.ctx(), preview_id(), action);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Err(error) = self.settings.save() {
            eprintln!("无法保存设置，{error}");
        }
    }
}

fn main() -> eframe::Result {
    let path = imageviewer_core::startup_path();
    let settings = Settings::load();
    let options = eframe::NativeOptions {
        // 让照片和文字的颜色不受渲染抖动影响。
        dithering: false,
        viewport: settings
            .gallery_window
            .builder([1024., 768.])
            .with_min_inner_size([420., 320.])
            .with_app_id("io.github.gyl30.ImageViewerRust")
            .with_icon(ui::app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "ImageViewer",
        options,
        Box::new(move |cc| {
            ui::init(&cc.egui_ctx, settings.theme());
            Ok(Box::new(App {
                system_theme: imageviewer_core::theme::SystemTheme::watch(repaint(&cc.egui_ctx)),
                startup_path: path,
                settings,
                catalog: Catalog::default(),
                gallery: Gallery::new(platform::cache_dir())?,
                viewer: None,
                dialog: None,
                notice: None,
                scanner: Worker::new("scanner")?,
                decoder: media::PreviewDecoder::new()?,
            }))
        }),
    )
}
