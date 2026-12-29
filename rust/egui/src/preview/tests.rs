use super::*;
use egui::{Key, Modifiers, RawInput, ViewportId};

#[derive(Default)]
struct Window {
    ctx: Context,
    preview: Preview,
    settings: crate::Settings,
    width: Option<f32>,
    index: usize,
    blocked: bool,
    fullscreen: bool,
    image: Option<Arc<egui::Mesh>>,
}

impl Window {
    fn update(&mut self, time: f64, key: Option<Key>) -> (Option<Action>, Vec<ViewportCommand>) {
        self.events(
            time,
            key.into_iter().map(|k| press(k, Modifiers::NONE)).collect(),
        )
    }

    fn events(&mut self, time: f64, events: Vec<Event>) -> (Option<Action>, Vec<ViewportCommand>) {
        let mut raw = RawInput {
            events,
            time: Some(time),
            screen_rect: self
                .width
                .map(|w| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 600.))),
            ..Default::default()
        };
        raw.viewports.get_mut(&ViewportId::ROOT).unwrap().fullscreen = Some(self.fullscreen);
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
        self.image = output
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                    Some(mesh)
                }
                _ => None,
            });
        (
            result,
            output.viewport_output[&ViewportId::ROOT].commands.clone(),
        )
    }
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

#[test]
fn rapid_navigation_uses_each_press_and_never_targets_the_previous_file_for_deletion() {
    let mut window = Window::default();
    window.update(0., None);
    let next = press(Key::ArrowRight, Modifiers::NONE);
    let delete = press(Key::Delete, Modifiers::NONE);
    assert!(matches!(
        window.events(1., vec![next.clone(), next, delete]).0,
        Some(Action::Navigate(2))
    ));
    let end = press(Key::End, Modifiers::NONE);
    let previous = press(Key::ArrowLeft, Modifiers::NONE);
    assert!(matches!(
        window.events(2., vec![end, previous]).0,
        Some(Action::Navigate(1))
    ));
}

#[test]
fn rapid_rotation_and_flip_follow_screen_axes_in_press_order() {
    let mut window = Window::default();
    window.preview.loaded(
        &window.ctx,
        Frame {
            pixels: image::RgbaImage::new(128, 96).into(),
            delay: None,
            status: String::new(),
        },
    );
    window.update(0., None);
    window.events(
        1.,
        vec![
            press(Key::R, Modifiers::CTRL),
            press(Key::H, Modifiers::CTRL),
        ],
    );
    assert_eq!(
        window.preview.view.uv(),
        [
            egui::pos2(0., 0.),
            egui::pos2(0., 1.),
            egui::pos2(1., 1.),
            egui::pos2(1., 0.)
        ]
    );
}

#[test]
fn zoom_uses_the_pointer_at_the_event_even_if_it_moves_before_redraw() {
    let mut window = Window {
        width: Some(800.),
        ..Default::default()
    };
    window.preview.loaded(
        &window.ctx,
        Frame {
            pixels: image::RgbaImage::new(1200, 800).into(),
            delay: None,
            status: String::new(),
        },
    );
    window.update(0., None);
    window.events(
        1.,
        vec![
            Event::PointerMoved(egui::pos2(300., 300.)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: egui::vec2(0., 1.),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::CTRL,
            },
            Event::PointerMoved(egui::pos2(500., 300.)),
        ],
    );
    assert!(
        (window.preview.view.offset.x - 20.).abs() < 0.01,
        "{:?}",
        window.preview.view.offset
    );
}

#[test]
fn rapid_zoom_keeps_each_key_press_and_wheel_notch() {
    let mut window = Window {
        width: Some(800.),
        ..Default::default()
    };
    window.preview.loaded(
        &window.ctx,
        Frame {
            pixels: image::RgbaImage::new(128, 96).into(),
            delay: None,
            status: String::new(),
        },
    );
    window.update(0., None);
    let zoom = press(Key::Equals, Modifiers::NONE);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: egui::vec2(0., 1.),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::CTRL,
    };
    for (i, events) in [
        vec![zoom.clone(), zoom],
        vec![
            Event::PointerMoved(egui::pos2(400., 300.)),
            wheel.clone(),
            wheel,
        ],
    ]
    .into_iter()
    .enumerate()
    {
        window.update(1. + 2. * i as f64, Some(Key::Num0));
        window.events(2. + 2. * i as f64, events);
        let scale = window.preview.view.scale(
            window.settings.preview.mode,
            egui::vec2(128., 96.),
            egui::vec2(800., 520.),
        );
        assert_eq!(zoom_label(scale), "144%");
    }
}

#[test]
fn x11_zoom_counts_notches_and_keeps_interleaved_key_presses() {
    let mut window = Window::default();
    window.preview.wheel_buttons = true;
    window.preview.loaded(
        &window.ctx,
        Frame {
            pixels: image::RgbaImage::new(128, 96).into(),
            delay: None,
            status: String::new(),
        },
    );
    window.update(0., None);
    let line = |dy| Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: egui::vec2(0., dy),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::CTRL,
    };
    let reset = press(Key::Num0, Modifiers::NONE);
    for (i, (events, percent)) in [
        (vec![line(1.), line(1.)], "120%"),
        (vec![line(1.), line(1.), line(1.), line(1.)], "144%"),
        (vec![line(1.), line(1.), line(-1.), line(-1.)], "100%"),
        (vec![line(1.), reset.clone(), line(-1.)], "83%"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut batch = vec![Event::PointerMoved(egui::pos2(50., 90.)), reset.clone()];
        batch.extend(events);
        window.events(1. + i as f64, batch);
        let scale = window.preview.view.scale(
            window.settings.preview.mode,
            egui::vec2(128., 96.),
            egui::vec2(800., 520.),
        );
        assert_eq!(zoom_label(scale), percent);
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
    let mut commands = Vec::new();
    preview.input_commands(&input, false, Some(egui::vec2(200., 0.)), &mut commands);
    assert!(commands.is_empty());
    assert_eq!(preview.view.offset, egui::vec2(30., 0.));
}

#[test]
fn compact_preview_keeps_keyboard_access_to_zoom_modes() {
    let mut window = Window {
        width: Some(440.),
        ..Default::default()
    };
    window.update(0., None);
    window.events(1., vec![press(Key::F10, Modifiers::SHIFT)]);
    assert!(Popup::is_any_open(&window.ctx));
    window.update(2., Some(Key::ArrowDown));
    window.update(3., Some(Key::ArrowDown));
    window.update(4., Some(Key::ArrowRight));
    window.update(5., Some(Key::ArrowDown));
    window.update(6., Some(Key::ArrowDown));
    window.update(7., Some(Key::ArrowDown));
    window.update(8., Some(Key::Enter));
    assert!(!Popup::is_any_open(&window.ctx));
    assert!(window.settings.preview.mode == Mode::Actual);
    assert!(matches!(
        window.update(9., Some(Key::End)).0,
        Some(Action::Navigate(2))
    ));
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
    window.preview.reset(false);
    window.preview.failed("文件已移走".into());
    window.update(25., None);
    assert!(window.update(28., None).0.is_none());
    window.settings.preview.looping = true;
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
            pixels: image::RgbaImage::new(32, 12).into(),
            delay: None,
            status: String::new(),
        },
    );
    let file = Path::new("foo%1.jpg");
    assert!(matches!(
        window.update(0., Some(Key::Space)).0,
        Some(Action::Navigate(1))
    ));
    assert_eq!(
        window.preview.title(file, window.index, 3),
        "Viewer - foo%1.jpg (32x12) [1/3]"
    );
    window.index = 2;
    assert!(window.update(1., Some(Key::Space)).0.is_none());
    assert_eq!(
        window.preview.title(file, window.index, 3),
        "Viewer - foo%1.jpg (32x12) [3/3]"
    );
    window.preview.reset(false);
    assert_eq!(window.preview.title(file, 2, 3), "正在打开 foo%1.jpg…");
    window.preview.failed("无效图片".into());
    assert_eq!(window.preview.title(file, 2, 3), "加载图片失败");
}

#[test]
fn static_texture_reuse_requires_matching_decoded_pixels() {
    let mut preview = Preview::default();
    let ctx = Context::default();
    let load = |preview: &mut Preview, pixels| {
        preview.reset(false);
        preview.loaded(
            &ctx,
            Frame {
                pixels,
                delay: None,
                status: String::new(),
            },
        );
        let Content::Image {
            texture: PreviewTexture::Single(texture),
            ..
        } = &preview.content
        else {
            panic!("小图片应当使用单个纹理");
        };
        texture.id()
    };
    let pixels = std::sync::Arc::new(image::RgbaImage::new(2, 3));
    let first = load(&mut preview, pixels.clone());
    let other = load(&mut preview, image::RgbaImage::new(2, 3).into());
    assert_ne!(first, other);
    assert_eq!(first, load(&mut preview, pixels.clone()));
    preview.clear_cache();
    assert_ne!(first, load(&mut preview, pixels));
}

#[test]
fn navigation_preserves_the_rendered_frame_only_during_the_loading_grace_period() {
    let mut window = Window {
        fullscreen: true,
        ..Default::default()
    };
    window.settings.preview.mode = Mode::Actual;
    let load = |window: &mut Window| {
        window.preview.loaded(
            &window.ctx,
            Frame {
                pixels: image::RgbaImage::new(128, 96).into(),
                delay: None,
                status: String::new(),
            },
        );
    };
    load(&mut window);
    window.events(
        0.,
        vec![
            press(Key::R, Modifiers::CTRL),
            press(Key::Equals, Modifiers::NONE),
        ],
    );
    let first = window.image.take().unwrap();
    window.preview.reset(true);
    window.update(0.01, None);
    assert_eq!(window.image, Some(first));
    if let Content::Loading { hint_at, .. } = &mut window.preview.content {
        *hint_at -= Duration::from_millis(200);
    }
    window.update(0.2, None);
    assert!(window.image.is_none());

    let interruptions: [fn(&mut Preview); 4] = [
        |p| p.reset(false),
        |p| {
            p.reset(true);
            p.failed("损坏".into());
        },
        |p| {
            p.reset(true);
            p.reset(true);
        },
        |p| {
            p.discard_frame();
            p.reset(true);
        },
    ];
    for interrupt in interruptions {
        load(&mut window);
        window.update(1., None);
        assert!(window.image.is_some());
        interrupt(&mut window.preview);
        window.update(1., None);
        assert!(window.image.is_none());
    }
}
