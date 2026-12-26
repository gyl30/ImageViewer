use accesskit_unix::Adapter;
use eframe::egui::{
    Context, Event, FullOutput, Plugin, RawInput, Ui, ViewportId,
    accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate},
    mutex::Mutex,
};
use std::sync::{Arc, Weak, mpsc};

#[derive(Clone)]
struct Handler {
    ctx: Context,
    actions: mpsc::Sender<ActionRequest>,
}

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.ctx.request_repaint_of(ViewportId::ROOT);
        None
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        if self.actions.send(request).is_ok() {
            self.ctx.request_repaint_of(ViewportId::ROOT);
        }
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {}
}

struct Window {
    adapter: Adapter,
    actions: mpsc::Receiver<ActionRequest>,
}

pub struct PreviewAccess {
    _window: Arc<Mutex<Window>>,
}

impl PreviewAccess {
    pub fn open(ctx: &Context) -> Self {
        let (actions, receiver) = mpsc::channel();
        let handler = Handler {
            ctx: ctx.clone(),
            actions,
        };
        let window = Arc::new(Mutex::new(Window {
            adapter: Adapter::new(handler.clone(), handler.clone(), handler),
            actions: receiver,
        }));
        ctx.add_plugin(PreviewPlugin::default());
        ctx.plugin::<PreviewPlugin>().lock().window = Arc::downgrade(&window);
        Self { _window: window }
    }
}

#[derive(Default)]
struct PreviewPlugin {
    window: Weak<Mutex<Window>>,
    preview_pass: bool,
}

impl Plugin for PreviewPlugin {
    fn debug_name(&self) -> &'static str {
        "Preview AccessKit"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        if input.viewport_id == crate::preview_id()
            && let Some(window) = self.window.upgrade()
        {
            let mut window = window.lock();
            window.adapter.update_window_focus_state(input.focused);
            input
                .events
                .extend(window.actions.try_iter().map(Event::AccessKitActionRequest));
        }
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        self.preview_pass = ui.ctx().viewport_id() == crate::preview_id();
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        if std::mem::take(&mut self.preview_pass)
            && let Some(window) = self.window.upgrade()
            && let Some(tree) = output.platform_output.accesskit_update.take()
        {
            window.lock().adapter.update_if_active(|| tree);
        }
    }
}
