use crate::{
    catalog::Catalog,
    media,
    preview::Preview,
    worker::{Results, Worker},
};
use eframe::egui;
use std::{path::PathBuf, sync::mpsc::TryRecvError, time::Instant};

pub use imageviewer_core::source::Source;
pub struct Session {
    pub source: Source,
    pub index: usize,
    pub view: Preview,
    pub window: egui::ViewportBuilder,
    #[cfg(target_os = "linux")]
    _accessibility: crate::accessibility::PreviewAccess,
    frames: Results<Result<media::Frame, String>>,
    deadline: Instant,
}

fn decode(
    worker: &Worker,
    ctx: &egui::Context,
    path: PathBuf,
) -> Results<Result<media::Frame, String>> {
    let max = ctx.input(|i| i.max_texture_side) as u32;
    worker.start(crate::repaint(ctx), move |_, send| {
        if let Err(e) = media::preview(&path, max, |frame| send(Ok(frame))) {
            send(Err(e));
        }
    })
}

impl Session {
    pub fn new(
        worker: &Worker,
        ctx: &egui::Context,
        catalog: &Catalog,
        source: Source,
        index: usize,
        window: egui::ViewportBuilder,
    ) -> Self {
        let frames = decode(worker, ctx, source.path(catalog, index).to_owned());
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
        worker: &Worker,
        ctx: &egui::Context,
        catalog: &Catalog,
        index: usize,
    ) {
        self.index = index;
        self.view.reset();
        self.frames = decode(worker, ctx, self.source.path(catalog, index).to_owned());
        self.deadline = Instant::now();
    }

    pub fn update(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        if now >= self.deadline {
            match self.frames.messages.try_recv() {
                Ok(Ok(frame)) => {
                    if let Some(delay) = frame.delay {
                        self.deadline = now + delay;
                    }
                    self.view.loaded(ctx, frame);
                }
                Ok(Err(error)) => self.view.failed(error),
                Err(TryRecvError::Disconnected | TryRecvError::Empty) => return,
            }
        }
        if self.deadline > now {
            ctx.request_repaint_after(self.deadline - now);
        }
    }
}
