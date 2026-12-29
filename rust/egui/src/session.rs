use crate::{catalog::Catalog, media, preview::Preview};
use eframe::egui;
use std::{sync::mpsc::TryRecvError, time::Instant};

pub use imageviewer_core::source::Source;
pub struct Session {
    pub source: Source,
    pub index: usize,
    pub view: Preview,
    pub window: egui::ViewportBuilder,
    #[cfg(target_os = "linux")]
    _accessibility: crate::accessibility::PreviewAccess,
    frames: media::PreviewStream,
    deadline: Instant,
}

impl Session {
    pub fn new(
        decoder: &media::PreviewDecoder,
        ctx: &egui::Context,
        catalog: &Catalog,
        source: Source,
        index: usize,
        window: egui::ViewportBuilder,
    ) -> Self {
        let frames = decoder.start(source.path(catalog, index), None, crate::repaint(ctx));
        Self {
            source,
            index,
            window,
            #[cfg(target_os = "linux")]
            _accessibility: crate::accessibility::PreviewAccess::open(ctx),
            view: Preview::default(),
            frames,
            deadline: Instant::now(),
        }
    }

    pub fn navigate(
        &mut self,
        decoder: &media::PreviewDecoder,
        ctx: &egui::Context,
        catalog: &Catalog,
        index: usize,
    ) {
        let adjacent = self.source.adjacent(catalog, self.index, index);
        self.frames = decoder.start(
            self.source.path(catalog, index),
            adjacent,
            crate::repaint(ctx),
        );
        self.view.reset(self.index != index);
        self.index = index;
        self.deadline = Instant::now();
    }

    pub fn update(&mut self, ctx: &egui::Context, catalog: &Catalog, gallery: &crate::Gallery) {
        let now = Instant::now();
        if now >= self.deadline {
            match self.frames.try_recv() {
                Ok(Ok(frame)) => {
                    if let Some(delay) = frame.delay {
                        self.deadline = now + delay;
                    }
                    self.view.loaded(ctx, frame);
                }
                Ok(Err(error)) => self.view.failed(error),
                Err(TryRecvError::Empty) => {
                    if self.view.needs_thumbnail()
                        && let Some(version) = self.frames.loading_version()
                        && let Some(i) = self.source.gallery_index(catalog, self.index)
                        && let Some(thumb) =
                            gallery.thumbnails.preview(&catalog.photos()[i], version)
                    {
                        self.view.show_thumbnail(thumb);
                    }
                    return;
                }
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if self.deadline > now {
            ctx.request_repaint_after(self.deadline - now);
        }
    }
}
