use super::*;
use egui::{Key, Modifiers, RawInput, ViewportId};

#[derive(Default)]
struct Window {
    ctx: Context,
    preview: Preview,
    settings: PreviewSettings,
    width: Option<f32>,
    index: usize,
    blocked: bool,
    fullscreen: bool,
}

impl Window {
    fn update(&mut self, time: f64, key: Option<Key>) -> (Option<Action>, Vec<ViewportCommand>) {
        let mut raw = RawInput {
            time: Some(time),
            screen_rect: self
                .width
                .map(|w| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 600.))),
            ..Default::default()
        };
        raw.viewports.get_mut(&ViewportId::ROOT).unwrap().fullscreen = Some(self.fullscreen);
        if let Some(key) = key {
            raw.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        let mut result = None;
        let output = self.ctx.run_ui(raw, |ui| {
            result = self.preview.ui(
                ui,
                Path::new("foo%1.jpg"),
                self.index,
                3,
                &mut self.settings,
                self.blocked,
            );
        });
        (
            result,
            output.viewport_output[&ViewportId::ROOT].commands.clone(),
        )
    }
}

#[test]
fn horizontal_control_wheel_pans_without_switching_to_manual_zoom() {
    let mut preview = Preview::default();
    let mut input = egui::InputState::default();
    input.events.push(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: egui::vec2(30., 0.),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::CTRL,
    });
    assert!(preview.wheel(&input, egui::vec2(200., 0.)).is_none());
    assert_eq!(preview.view.offset, egui::vec2(30., 0.));
}

#[test]
fn folded_preview_buttons_transfer_focus_to_more() {
    // 首图跳过禁用的“上一张”，第六、七个可聚焦按钮分别是右转和播放。
    for tabs in [6, 7] {
        let mut window = Window {
            width: Some(1200.),
            ..Default::default()
        };
        window.update(0., None);
        for i in 1..=tabs {
            window.update(i as f64, Some(Key::Tab));
        }
        window.width = Some(440.);
        window.update(8., None);
        assert!(window.update(9., Some(Key::Space)).0.is_none());
        assert!(Popup::is_any_open(&window.ctx));
        assert!(window.update(10., Some(Key::Escape)).0.is_none());
        assert!(!Popup::is_any_open(&window.ctx));
        assert!(matches!(
            window.update(11., Some(Key::End)).0,
            Some(Action::Navigate(2))
        ));
    }
}

#[test]
fn slideshow_waits_for_decode_and_skips_failures_until_last_image() {
    let mut window = Window::default();
    window.update(0., Some(Key::F5));
    assert!(window.update(20., None).0.is_none());
    window.preview.failed("文件已损坏".into());
    assert!(window.update(21., None).0.is_none());
    assert!(window.update(23., None).0.is_none());
    assert!(matches!(
        window.update(24., None).0,
        Some(Action::Navigate(1))
    ));
    window.index = 2;
    window.preview.reset();
    window.preview.failed("文件已移走".into());
    window.update(25., None);
    assert!(window.update(28., None).0.is_none());
    window.settings.looping = true;
    window.update(29., Some(Key::F5));
    window.update(30., None);
    assert!(matches!(
        window.update(33., None).0,
        Some(Action::Navigate(0))
    ));
}

#[test]
fn escape_leaves_fullscreen_before_closing_and_modal_blocks_keys() {
    let mut window = Window {
        fullscreen: true,
        ..Default::default()
    };
    let (action, commands) = window.update(0., Some(Key::Escape));
    assert!(action.is_none());
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::Fullscreen(false)))
    );
    window.fullscreen = false;
    window.blocked = true;
    assert!(window.update(1., Some(Key::Delete)).0.is_none());
    window.blocked = false;
    assert!(
        matches!(window.update(2.,Some(Key::Delete)).0,Some(Action::Trash(path)) if path==Path::new("foo%1.jpg"))
    );
    assert!(matches!(
        window.update(3., Some(Key::Escape)).0,
        Some(Action::ClosePreview)
    ));
}

#[test]
fn title_keeps_filename_and_updates_on_navigation() {
    let mut window = Window::default();
    window.preview.loaded(
        &window.ctx,
        Frame {
            pixels: image::RgbaImage::new(32, 12),
            delay: None,
            status: String::new(),
        },
    );
    let (action, commands) = window.update(0., Some(Key::Space));
    assert!(matches!(action, Some(Action::Navigate(1))));
    assert!(commands.iter().any(
        |cmd| matches!(cmd,ViewportCommand::Title(t) if t=="Viewer - foo%1.jpg (32x12) [1/3]")
    ));
    window.index = 2;
    let (action, commands) = window.update(1., Some(Key::Space));
    assert!(action.is_none());
    assert!(commands.iter().any(
        |cmd| matches!(cmd,ViewportCommand::Title(t) if t=="Viewer - foo%1.jpg (32x12) [3/3]")
    ));
}
