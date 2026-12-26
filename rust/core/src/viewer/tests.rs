use super::*;
use Action::*;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/release/fixtures")
}

fn wait_for(viewer: &mut Viewer, ready: impl Fn(&mut Viewer) -> bool) {
    let start = Instant::now();
    loop {
        viewer.tick();
        if ready(viewer) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{}",
            viewer.status(false)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn gallery() -> Viewer {
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(fixtures()));
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    assert_eq!(v.gallery(1200., 800.).len(), 5);
    v
}

#[test]
fn gallery_and_preview_keep_separate_file_targets() {
    let mut v = gallery();
    v.dispatch(Preview(2));
    v.dispatch(Select(4));
    let jpg = fixtures().join("color.jpg");
    let webp = fixtures().join("color.webp");
    assert_eq!(v.current(true), Some(jpg.as_path()));
    assert_eq!(v.current(false), Some(webp.as_path()));
    v.remove(&webp);
    assert_eq!(v.current(false), None);
    assert_eq!(v.current(true), Some(jpg.as_path()));
    v.dispatch(Select(0));
    v.dispatch(Close);
    assert_eq!(v.current(true), None);
    assert!(v.current(false).unwrap().ends_with("color.bmp"));
}

#[test]
fn thumbnail_loads_progressively_and_selection_follows_the_viewport() {
    let mut v = gallery();
    wait_for(&mut v, |v| {
        v.gallery(1200., 800.)
            .iter()
            .all(|card| card.image.is_some())
    });
    v.gallery(220., 140.);
    v.key("home", false, false, false, false);
    assert!(v.gallery(220., 140.)[0].selected);
    v.dispatch(Scroll(500.));
    let cards = v.gallery(220., 140.);
    assert!(!cards.is_empty());
    assert!(
        cards
            .iter()
            .all(|c| c.index > 0 && c.y < 140. && c.y + c.h > 0.)
    );
    assert_eq!(v.current(false), None);
    v.key("end", false, false, false, false);
    assert!(
        v.gallery(220., 140.)
            .iter()
            .any(|c| c.selected && c.index == 4)
    );
}

#[test]
fn preview_survives_resort_and_escape_exits_fullscreen_first() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(Reverse);
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    assert!(v.catalog.photos[0].path.ends_with("color.webp"));
    v.dispatch(Next);
    assert!(v.current(true).unwrap().ends_with("color.gif"));
    v.key("f11", false, false, false, true);
    assert!(v.fullscreen());
    v.key("escape", false, false, false, true);
    assert!(!v.fullscreen() && v.has_preview());
    v.key("escape", false, false, false, true);
    assert!(!v.has_preview());
}

#[test]
fn animation_preserves_rotation_across_frames_and_zoom_reuses_pixels() {
    let mut v = gallery();
    v.dispatch(Preview(1));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    v.dispatch(RotateRight);
    v.dispatch(FlipH);
    let first = v.preview(500., 300.).unwrap();
    let id = first.image.unwrap().id;
    assert_eq!((first.w, first.h), (96., 128.));
    v.dispatch(Zoom(2.));
    let zoom = v.preview(500., 300.).unwrap();
    assert_eq!(zoom.image.unwrap().id, id);
    assert_eq!((zoom.w, zoom.h), (192., 256.));
    wait_for(&mut v, |v| {
        v.preview(500., 300.).unwrap().image.unwrap().id != id
    });
    let next = v.preview(500., 300.).unwrap();
    assert_eq!(next.image.unwrap().pixels.dimensions(), (96, 128));
    assert_eq!((next.w, next.h), (192., 256.));
}

#[test]
fn duplicate_wheel_events_do_not_skip_an_image() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(Wheel(60.));
    v.dispatch(Wheel(60.));
    assert!(v.current(true).unwrap().ends_with("color.gif"));
    v.dispatch(Next);
    assert!(v.current(true).unwrap().ends_with("color.jpg"));
}

#[test]
fn toolbar_and_overflow_keep_actions_reachable_once() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    for width in [420., 539., 540., 1200.] {
        for playing in [false, true] {
            if playing {
                v.dispatch(Slideshow);
            }
            let bar = v.toolbar(true, width);
            let more = v.menu(Menu::More, true, width);
            for action in [RotateRight, Slideshow, FitWidth, Next, Previous] {
                let display = v.menu(Menu::Display, true, width);
                assert_eq!(
                    bar.iter()
                        .chain(&more)
                        .chain(&display)
                        .filter(|t| t.command == Command::Run(action.clone()))
                        .count(),
                    1
                );
            }
            assert!(bar.iter().any(|t| t.command == Command::Show(Menu::More)));
            assert!(
                !bar.iter()
                    .find(|t| t.command == Command::Run(Previous))
                    .unwrap()
                    .enabled
            );
            if playing {
                assert!(bar.iter().any(|t| t.icon == Some(crate::icons::PAUSE)));
                v.dispatch(Slideshow);
            }
        }
    }
    v.dispatch(Last);
    assert!(
        v.toolbar(true, 420.)
            .iter()
            .any(|t| t.command == Command::Run(Next) && !t.enabled)
    );
}

#[test]
fn menu_shortcuts_and_explicit_settings_do_not_cycle() {
    let mut v = gallery();
    assert_eq!(Menu::shortcut("O", true, true, false), Some(Menu::Recent));
    assert!(!v.key("o", true, false, true, false));
    assert!(matches!(v.catalog.state, State::Ready(_)));
    let items = v.menu(Menu::Recent, false, 500.);
    assert_eq!(
        Menu::Recent.numbered("1", &items),
        Some(Command::Run(Open(fixtures())))
    );
    v.dispatch(Interval(30));
    assert!(
        v.menu(Menu::Interval, true, 600.)
            .iter()
            .any(|t| t.label.starts_with('✓') && t.command == Command::Run(Interval(30)))
    );
    v.dispatch(Sort(SortKey::Size));
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    v.dispatch(Sort(SortKey::Size));
    assert!(matches!(v.catalog.state, State::Ready(_)));
    assert_eq!(v.settings.sort.key, SortKey::Size);
}

#[test]
fn control_focus_skips_unavailable_actions_and_labels() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    let items = v.toolbar(true, 420.);
    assert_eq!(
        navigate_controls(&items, None, Some(0), "tab", false),
        Navigation::Focus(Some(3))
    );
    assert_eq!(
        navigate_controls(&items, None, Some(3), "enter", false),
        Navigation::Activate(Command::Run(Next))
    );
    assert_eq!(
        navigate_controls(&items, None, Some(0), "tab", true),
        Navigation::Focus(None)
    );
    assert_eq!(
        navigate_controls(&items, None, None, "right", false),
        Navigation::Pass
    );
}

#[test]
fn animation_only_invalidates_preview() {
    let mut v = gallery();
    wait_for(&mut v, |v| !v.busy());
    v.dispatch(Preview(1));
    let start = Instant::now();
    loop {
        let updates = v.tick();
        assert!(!updates.gallery);
        if updates.preview {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
}
