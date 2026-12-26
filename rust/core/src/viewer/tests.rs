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
    assert!(v.current(false).unwrap().ends_with("color.png"));
    assert_eq!(v.current(true), Some(jpg.as_path()));
    v.dispatch(Select(0));
    v.dispatch(Close);
    assert_eq!(v.current(true), None);
    assert!(v.current(false).unwrap().ends_with("color.bmp"));
}

#[test]
fn gallery_deletion_selects_successor_then_previous_until_empty() {
    let mut v = gallery();
    v.dispatch(Select(2));
    for (removed, next) in [
        ("jpg", Some("png")),
        ("png", Some("webp")),
        ("webp", Some("gif")),
        ("gif", Some("bmp")),
        ("bmp", None),
    ] {
        v.remove(&fixtures().join(format!("color.{removed}")));
        let cards = v.gallery(440., 240.);
        let selected = cards.iter().find(|c| c.selected).map(|c| c.name.clone());
        assert_eq!(selected, next.map(|ext| format!("color.{ext}")));
        assert_eq!(v.current(false).is_some(), next.is_some());
    }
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
fn home_after_resize_reveals_first_photo() {
    let mut v = gallery();
    v.gallery(514., 272.);
    v.key("home", false, false, false, false);
    let cards = v.gallery(514., 272.);
    assert!(cards.iter().any(|c| c.index == 0 && c.selected));
}

#[test]
fn gallery_navigation_survives_resize_before_redraw() {
    use proptest::prelude::*;

    let viewer = std::cell::RefCell::new(gallery());
    proptest!(|(before in 440u16..1280, after in 440u16..1280,
                height in 220u16..680, to_end in any::<bool>())| {
        let mut v = viewer.borrow_mut();
        let (from, to, target) = if to_end { ("home", "end", 4) } else { ("end", "home", 0) };
        v.gallery(1200., 800.);
        v.gallery(before.into(), 320.);
        v.key(from, false, false, false, false);
        v.gallery(before.into(), 320.);
        v.key(to, false, false, false, false);
        let cards = v.gallery(after.into(), height.into());
        prop_assert!(cards.iter().any(|c| c.selected && c.index == target));
    });
}

#[test]
fn gallery_inputs_before_redraw_follow_event_order() {
    let mut v = gallery();
    v.gallery(440., 220.);
    v.dispatch(Scroll(1000.));
    v.key("home", false, false, false, false);
    let cards = v.gallery(440., 220.);
    assert!(cards.iter().any(|c| c.index == 0 && c.selected));

    v.key("end", false, false, false, false);
    v.dispatch(Select(1));
    let cards = v.gallery(440., 220.);
    assert!(cards.iter().any(|c| c.index == 1 && c.selected));

    v.key("end", false, false, false, false);
    v.dispatch(Scroll(-1000.));
    let cards = v.gallery(440., 220.);
    assert!(cards.iter().any(|c| c.index == 0));
    assert!(v.current(false).is_none());
}

#[test]
fn preview_navigation_before_first_layout_reveals_matching_photo() {
    let mut v = gallery();
    v.dispatch(Preview(1));
    v.dispatch(Reverse);
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    v.dispatch(First);
    v.dispatch(Close);
    let cards = v.gallery(440., 220.);
    assert!(cards.iter().any(|c| c.selected && c.name == "color.bmp"));
    assert!(v.key("enter", false, false, false, false));
    assert!(v.current(true).unwrap().ends_with("color.bmp"));
}

#[test]
fn gallery_selection_requires_a_visible_part_of_the_photo() {
    use proptest::prelude::*;

    let viewer = std::cell::RefCell::new(gallery());
    proptest!(|(width in 420u16..650, height in 240u16..320, delta in -1i8..=1)| {
        let mut v = viewer.borrow_mut();
        let (w, h) = (f32::from(width), f32::from(height));
        v.gallery(w, h);
        v.key("home", false, false, false, false);
        let cards = v.gallery(w, h);
        let first = cards.iter().find(|c| c.index == 0 && c.selected)
            .ok_or_else(|| TestCaseError::fail("Home 后没有选中首图"))?;
        v.dispatch(Scroll(first.y + first.h + f32::from(delta)));
        let cards = v.gallery(w, h);
        prop_assert_eq!(cards.iter().any(|c| c.index == 0), delta < 0);
        prop_assert_eq!(v.current(false).is_some(), delta < 0);
    });
}

#[test]
fn preview_survives_resort_and_escape_exits_fullscreen_first() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(Reverse);
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    assert!(v.catalog.photos()[0].path.ends_with("color.webp"));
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
fn preview_navigation_follows_paths_across_gallery_changes() {
    let other = tempfile::tempdir().unwrap();
    for name in ["color.bmp", "color.gif"] {
        std::fs::copy(fixtures().join(name), other.path().join(name)).unwrap();
    }
    for (change, expected) in [
        (Reverse, fixtures().join("color.gif")),
        (Open(other.path().into()), other.path().join("color.bmp")),
    ] {
        let mut v = gallery();
        v.dispatch(Preview(0));
        v.dispatch(change);
        wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
        v.gallery(440., 280.);
        v.dispatch(Select(0));
        v.dispatch(Next);
        v.dispatch(Close);
        v.gallery(440., 280.);
        v.key("enter", false, false, false, false);
        assert_eq!(v.current(true), Some(expected.as_path()));
    }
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
    let intervals = v.menu(Menu::Interval, true, 600.);
    for seconds in 1..=60 {
        assert!(
            intervals
                .iter()
                .any(|t| t.enabled && t.command == Command::Run(Interval(seconds)))
        );
    }
    v.dispatch(Interval(17));
    assert!(
        v.menu(Menu::Interval, true, 600.)
            .iter()
            .any(|t| t.label.starts_with('✓') && t.command == Command::Run(Interval(17)))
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

#[test]
fn preview_focus_follows_the_command_across_resize() {
    use proptest::prelude::*;

    let mut viewer = gallery();
    viewer.dispatch(Preview(0));
    proptest!(|(
        before in 420u16..=1600,
        after in 420u16..=1600,
        tabs in 1usize..=6,
        space in any::<bool>(),
    )| {
        let bar = viewer.toolbar(true, before.into());
        let mut cursor = None;
        for _ in 0..tabs {
            let Navigation::Focus(next) = navigate_controls(&bar, None, cursor, "tab", true) else {
                return Err(TestCaseError::fail("Shift+Tab 未移动焦点"));
            };
            cursor = next;
        }
        let i = cursor.ok_or_else(|| TestCaseError::fail("工具栏过早失去焦点"))?;
        prop_assert!(bar[i].enabled);
        let focused = &bar[i].command;
        let resized = viewer.toolbar(true, after.into());
        let expected = if resized.iter().any(|t| &t.command == focused) {
            focused.clone()
        } else {
            prop_assert!(viewer.menu(Menu::More, true, after.into())
                .iter().any(|t| &t.command == focused));
            Command::Show(Menu::More)
        };
        let key = if space { "space" } else { "enter" };
        prop_assert_eq!(
            navigate_focused(&resized, None, Some(focused), key, false),
            Navigation::Activate(expected)
        );
    });
}

#[test]
fn invalid_focus_does_not_activate_the_first_item() {
    let mut viewer = gallery();
    viewer.dispatch(Preview(0));
    let bar = viewer.toolbar(true, 420.);
    for command in [Command::Run(Previous), Command::Label, Command::Run(Folder)] {
        assert_eq!(
            navigate_focused(&bar, None, Some(&command), "return", false),
            Navigation::Dismiss
        );
    }
    for focus in [1, bar.len()] {
        assert_eq!(
            navigate_controls(&bar, None, Some(focus), "return", false),
            Navigation::Dismiss
        );
    }
    let recent = viewer.menu(Menu::Recent, false, 420.);
    assert_eq!(
        navigate_controls(&recent, Some(Menu::Recent), None, "enter", false),
        Navigation::Activate(Command::Run(Open(fixtures())))
    );
}

#[test]
fn keyboard_navigation_respects_boundaries_and_fullscreen() {
    use proptest::prelude::*;
    let session = std::cell::RefCell::new(gallery());
    proptest!(|(start in 0usize..5, keys in prop::collection::vec(0usize..10, 1..25))| {
        let mut viewer = session.borrow_mut();
        viewer.dispatch(Close);
        viewer.dispatch(Preview(start));
        let mut index = start;
        let mut full = false;
        for k in keys {
            let key = ["home", "end", "left", "backspace", "h", "right", "space", "l", "f11", "escape"][k];
            prop_assert!(viewer.key(key, false, false, false, true));
            match k {
                0 => index = 0,
                1 => index = 4,
                2..=4 => index = index.saturating_sub(1),
                5..=7 => index = (index + 1).min(4),
                8 => full = !full,
                _ if full => full = false,
                _ => {
                    prop_assert!(!viewer.has_preview());
                    break;
                }
            }
            prop_assert_eq!(viewer.current(true), Some(viewer.catalog.photos()[index].path.as_path()));
            prop_assert_eq!(viewer.fullscreen(), full);
        }
    });
}
