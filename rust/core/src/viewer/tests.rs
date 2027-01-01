use super::*;
use crate::theme::Theme;
use Action::*;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/release/fixtures")
}

fn wait_for(viewer: &mut Viewer, ready: impl Fn(&mut Viewer) -> bool) {
    let start = Instant::now();
    loop {
        viewer.tick(false);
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
fn only_a_stable_gallery_selection_requests_an_early_preview() {
    let mut v = gallery();
    wait_for(&mut v, |v| !v.busy());
    v.dispatch(Select(Some(0)));
    assert!(!v.busy());
    v.dispatch(Select(None));
    v.enable_selection_prefetch();
    assert!(!v.busy());
    let start = Instant::now();
    assert!(v.key("home", false, false, false, false));
    v.tick_at(start + Duration::from_millis(20), false);
    assert!(v.busy());
    v.dispatch(Select(None));
    assert!(!v.busy());
    v.dispatch(Select(Some(3)));
    assert!(v.busy());
    v.tick_at(Instant::now() + Duration::from_millis(50), false);
    assert!(!v.busy());
    assert!(!v.has_preview());
    assert!(v.key("enter", false, false, false, false));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    assert_eq!(
        v.current(true),
        Some(fixtures().join("color.png").as_path())
    );
}

#[test]
fn gallery_scan_and_thumbnails_finish_without_polling() {
    let mut viewer = Viewer::with_settings(Settings::default(), None).unwrap();
    viewer.dispatch(Open(fixtures()));
    let (tx, rx) = std::sync::mpsc::channel();
    viewer.watch_workers(move || {
        let _ = tx.send(());
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        viewer.tick(false);
        let cards = viewer.gallery(1200., 800.);
        if !viewer.busy() {
            assert_eq!(cards.len(), 5);
            assert!(cards.iter().all(|card| card.image.is_some()));
            break;
        }
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("扫描和缩略图完成均应唤醒图库");
    }
}

#[test]
fn polling_a_ready_preview_receives_the_first_frame_only_once() {
    let mut viewer = Viewer::with_settings(Settings::default(), None).unwrap();
    assert!(!viewer.poll_preview());
    viewer.dispatch(Open(fixtures().join("color.png")));
    let start = Instant::now();
    while !viewer.poll_preview() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    let frame = viewer.preview(500., 300.).unwrap().image.unwrap();
    assert_eq!(frame.pixels.dimensions(), (128, 96));
    assert!(!viewer.poll_preview());
    viewer.tick(false);
    assert_eq!(
        viewer.preview(500., 300.).unwrap().image.unwrap().id,
        frame.id
    );
}

#[test]
fn gallery_and_preview_keep_separate_file_targets() {
    let mut v = gallery();
    v.dispatch(Preview(2));
    v.dispatch(Select(Some(4)));
    let jpg = fixtures().join("color.jpg");
    let webp = fixtures().join("color.webp");
    assert_eq!(v.current(true), Some(jpg.as_path()));
    assert_eq!(v.current(false), Some(webp.as_path()));
    v.remove(&webp);
    assert!(v.current(false).unwrap().ends_with("color.png"));
    assert_eq!(v.current(true), Some(jpg.as_path()));
    v.dispatch(Select(Some(0)));
    v.dispatch(Close);
    assert_eq!(v.current(true), None);
    assert!(v.current(false).unwrap().ends_with("color.bmp"));
}

#[test]
fn gallery_background_menu_preserves_selection_without_targeting_the_file() {
    let mut v = gallery();
    v.dispatch(SelectContext(4));
    let target = fixtures().join("color.webp");
    let background = v.menu(Menu::Background, false);
    let photo = v.menu(Menu::Context, false);
    assert_eq!(
        background
            .iter()
            .map(|t| t.label.as_str())
            .collect::<Vec<_>>(),
        ["打开", "最近", "排序", "主题", "清空缓存"]
    );
    assert!(background.iter().all(|t| t.icon.is_none()));
    assert!(!background.iter().any(|t| matches!(
        t.command,
        Command::Copy(_) | Command::Run(PreviewPath(_) | TrashPath(_) | RevealPath(_))
    )));
    assert!(v.current(false).unwrap().ends_with("color.webp"));
    assert_eq!(
        photo
            .iter()
            .take(4)
            .filter(|t| t.enabled)
            .map(|t| &t.command)
            .collect::<Vec<_>>(),
        [
            &Command::Run(PreviewPath(target.clone())),
            &Command::Copy(Some(target.clone())),
            &Command::Run(RevealPath(target.clone())),
            &Command::Run(TrashPath(target))
        ]
    );
    assert_eq!(photo.len(), 4);

    v.dispatch(Select(None));
    assert_eq!(v.current(false), None);
    assert!(!v.key("enter", false, false, false, false));
    v.dispatch(TrashSelection);
    assert!(v.dialog().is_none());
}

#[test]
fn gallery_deletion_above_viewport_keeps_the_visible_photo_in_place() {
    for selected in [true, false] {
        let mut v = gallery();
        v.dispatch(Preview(3));
        let before = v
            .gallery(440., 220.)
            .into_iter()
            .find(|c| c.selected)
            .unwrap();
        if !selected {
            v.dispatch(Select(None));
        }
        v.remove(&fixtures().join("color.bmp"));
        let after = v
            .gallery(440., 220.)
            .into_iter()
            .find(|c| c.name == before.name)
            .unwrap();
        assert_eq!((after.y, after.selected), (before.y, selected));
        assert!(v.current(true).unwrap().ends_with("color.png"));
    }
}

#[test]
fn gallery_deletion_selects_successor_then_previous_until_empty() {
    let mut v = gallery();
    v.dispatch(Select(Some(2)));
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
fn preview_centers_the_card_without_changing_arrow_navigation() {
    let mut v = gallery();
    for height in [220., 520., 720.] {
        let selected = |v: &mut Viewer| {
            v.gallery(440., height)
                .into_iter()
                .find(|c| c.selected)
                .unwrap()
        };
        v.gallery(440., height);
        for key in ["home", "down", "down"] {
            v.key(key, false, false, false, false);
            v.gallery(440., height);
        }
        let card = selected(&mut v);
        assert_eq!(card.index, 2);
        assert_eq!(card.y, (height - card.h - 10.).max(10.));
        v.dispatch(Preview(2));
        let card = selected(&mut v);
        assert_eq!(card.y + card.h / 2., height / 2.);
        v.dispatch(Next);
        v.dispatch(Close);
        let card = selected(&mut v);
        assert_eq!(card.index, 3);
        assert_eq!(card.y + card.h / 2., height / 2.);
        v.dispatch(Scroll(20.));
        assert_eq!(selected(&mut v).y, card.y - 20.);
    }
}

#[test]
fn gallery_scroll_keys_follow_viewport_height() {
    let mut v = gallery();
    for (height, step) in [(325., 16.), (525., 26.), (725., 36.)] {
        v.gallery(440., height);
        v.key("g", false, false, false, false);
        let top = v.gallery(440., height)[0].y;
        for (key, distance) in [("j", step), ("k", 0.)] {
            assert!(v.key(key, false, false, false, false));
            assert_eq!(v.gallery(440., height)[0].y, top - distance);
        }
        for key in ["pagedown", "pageup"] {
            assert!(!v.key(key, false, true, false, false));
            assert!(v.key(key, false, false, false, false));
            let card = &v.gallery(440., height)[0];
            if key == "pagedown" {
                assert!(card.index > 0);
            } else {
                assert_eq!((card.index, card.y), (0, top));
            }
        }
    }
}

#[test]
fn gallery_inputs_before_redraw_follow_event_order() {
    let mut v = gallery();
    v.gallery(460., 220.);
    v.dispatch(Scroll(1000.));
    v.key("home", false, false, false, false);
    let cards = v.gallery(460., 220.);
    assert!(cards.iter().any(|c| c.index == 0 && c.selected));

    v.key("end", false, false, false, false);
    v.dispatch(Select(Some(1)));
    let cards = v.gallery(460., 220.);
    assert!(cards.iter().any(|c| c.index == 1 && c.selected));

    v.key("end", false, false, false, false);
    v.dispatch(Scroll(-1000.));
    let cards = v.gallery(460., 220.);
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
fn fullscreen_survives_reopening_and_restart_until_escape() {
    let mut v = gallery();
    v.dispatch(Fullscreen);
    v.dispatch(Preview(0));
    assert!(!v.fullscreen());
    v.dispatch(Fullscreen);
    v.dispatch(Slideshow);
    assert!(v.status(true).starts_with("播放中"));
    v.key("q", false, false, false, true);
    assert!(!v.has_preview() && !v.fullscreen());
    v.dispatch(Preview(1));
    assert!(v.fullscreen());
    assert!(!v.status(true).starts_with("播放中"));
    v.dispatch(Close);

    let saved = serde_json::to_vec(&v.settings).unwrap();
    let mut v = Viewer::with_settings(serde_json::from_slice(&saved).unwrap(), None).unwrap();
    let file = fixtures().join("color.png");
    v.dispatch(Open(file.clone()));
    assert!(v.fullscreen());
    v.key("escape", false, false, false, true);
    assert!(v.has_preview() && !v.fullscreen());
    v.dispatch(Close);
    v.dispatch(Open(file));
    assert!(!v.fullscreen());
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
        v.dispatch(Select(Some(0)));
        v.dispatch(Next);
        v.dispatch(Close);
        v.gallery(440., 280.);
        v.key("enter", false, false, false, false);
        assert_eq!(v.current(true), Some(expected.as_path()));
    }
}

#[test]
fn single_slide_keeps_the_view_until_explicit_navigation() {
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.settings.preview.looping = true;
    v.dispatch(Open(fixtures().join("color.bmp")));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    v.dispatch(RotateRight);
    v.dispatch(Zoom(2.));
    v.dispatch(Slideshow);
    let start = Instant::now();
    v.tick_at(start + Duration::from_secs(3), false);
    let card = v.preview(500., 300.).unwrap();
    assert_eq!((card.w, card.h), (192., 256.));
    v.settings.preview.looping = false;
    v.tick_at(start + Duration::from_secs(4), false);
    assert!(v.status(true).starts_with("播放中"));
    v.tick_at(start + Duration::from_secs(6), false);
    assert!(!v.status(true).starts_with("播放中"));

    for action in [First, Last] {
        v.dispatch(action);
        wait_for(&mut v, |v| !v.busy());
        let card = v.preview(500., 300.).unwrap();
        assert_eq!((card.w, card.h), (128., 96.));
        v.dispatch(RotateRight);
    }
}

#[test]
fn dismissing_a_dialog_gives_the_current_slide_a_full_interval() {
    for dialog in [Trash, Help(true), Help(false)] {
        let mut v = gallery();
        v.dispatch(Preview(0));
        wait_for(&mut v, |v| v.preview(500., 300.).is_some());
        v.dispatch(Slideshow);
        v.dispatch(dialog);
        let now = Instant::now();
        v.preview
            .as_mut()
            .unwrap()
            .restart_slide(now - Duration::from_secs(4));
        v.tick_at(now, false);
        assert!(v.current(true).unwrap().ends_with("color.bmp"));
        v.dispatch(Respond(false));
        v.tick_at(now + Duration::from_secs(2), false);
        assert!(v.current(true).unwrap().ends_with("color.bmp"));
        v.tick_at(now + Duration::from_secs(4), false);
        assert!(v.current(true).unwrap().ends_with("color.gif"));
    }
}

#[test]
fn preview_menu_keeps_the_target_until_a_full_interval_after_dismissal() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    v.dispatch(Slideshow);
    let start = Instant::now();
    for (seconds, open) in [(5, true), (12, true), (13, false), (15, false)] {
        v.tick_at(start + Duration::from_secs(seconds), open);
        assert!(v.current(true).unwrap().ends_with("color.bmp"));
    }
    v.tick_at(start + Duration::from_secs(16), false);
    assert!(v.current(true).unwrap().ends_with("color.gif"));
}

#[test]
fn preview_menu_restarts_the_timer_at_millisecond_precision() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    v.dispatch(Slideshow);
    use proptest::prelude::*;
    let slide = std::cell::RefCell::new(v.preview.take().unwrap());
    proptest!(|(ms in 100u64..=60000, hold in 0u64..120000)| {
        let mut slide = slide.borrow_mut();
        let settings = crate::view::PreviewSettings { seconds: ms as f64 / 1000., ..Default::default() };
        let start = Instant::now();
        let closed = start + Duration::from_millis(hold);
        slide.restart_slide(start);
        prop_assert!(!slide.due(start, &settings, true));
        prop_assert!(!slide.due(closed, &settings, true));
        prop_assert!(!slide.due(closed, &settings, false));
        prop_assert!(!slide.due(closed + Duration::from_millis(ms - 1), &settings, false));
        prop_assert!(slide.due(closed + Duration::from_millis(ms), &settings, false));
    });
}

#[test]
fn changing_the_interval_restarts_the_countdown_before_wrapping() {
    let mut v = gallery();
    v.settings.preview.looping = true;
    v.dispatch(Preview(4));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    v.dispatch(Slideshow);
    v.preview
        .as_mut()
        .unwrap()
        .restart_slide(Instant::now() - Duration::from_secs(2));
    v.dispatch(Interval(1));
    v.tick(false);
    assert!(v.current(true).unwrap().ends_with("color.webp"));
    v.tick_at(Instant::now() + Duration::from_secs(1), false);
    assert!(v.current(true).unwrap().ends_with("color.bmp"));
}

#[test]
fn navigation_keeps_the_painted_view_until_the_next_frame_arrives() {
    let mut v = gallery();
    v.dispatch(Preview(2));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    v.dispatch(RotateRight);
    v.dispatch(Zoom(2.));
    let before = v.preview_or_thumbnail(500., 300.).unwrap();

    v.dispatch(Next);
    assert!(v.current(true).unwrap().ends_with("color.png"));
    assert!(v.preview(500., 300.).is_none());
    assert!(v.zoom_label().is_empty());
    let during = v.preview_or_thumbnail(500., 300.).expect("翻图时画布为空");
    assert_eq!(
        (during.x, during.y, during.w, during.h),
        (before.x, before.y, before.w, before.h)
    );
    assert_eq!(during.image.unwrap().pixels, before.image.unwrap().pixels);

    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    let after = v.preview_or_thumbnail(500., 300.).unwrap();
    assert_eq!((after.w, after.h), (128., 96.));
    assert!(v.title(true).starts_with("Viewer - color.png"));
}

#[test]
fn a_loading_hint_retires_the_previous_frame() {
    let mut v = gallery();
    v.dispatch(Preview(2));
    v.dispatch(Original);
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    let (resume, blocked) = std::sync::mpsc::channel::<()>();
    let blocked = std::sync::Mutex::new(blocked);
    v.wake = Arc::new(move || {
        let _ = blocked.lock().unwrap().recv_timeout(Duration::from_secs(5));
    });
    v.dispatch(Next);
    assert!(v.preview_or_thumbnail(500., 300.).is_some());
    v.tick_at(Instant::now() + Duration::from_millis(201), false);
    assert!(v.status(true).starts_with("正在打开"));
    assert!(v.preview_or_thumbnail(500., 300.).is_none());
    drop(resume);
}

#[test]
fn a_transition_does_not_survive_cache_clear_reopen_or_another_navigation() {
    for action in [ClearCache, Preview(4), Next] {
        let mut v = gallery();
        v.dispatch(Preview(2));
        wait_for(&mut v, |v| v.preview(500., 300.).is_some());
        v.dispatch(Next);
        assert!(v.preview_or_thumbnail(500., 300.).is_some());
        v.dispatch(action);
        assert!(v.preview_or_thumbnail(500., 300.).is_none());
    }
}

#[test]
fn a_deleted_photo_is_never_a_navigation_placeholder() {
    for navigating in [false, true] {
        let mut v = gallery();
        v.dispatch(Preview(2));
        wait_for(&mut v, |v| v.preview(500., 300.).is_some());
        if navigating {
            v.dispatch(Next);
        }
        v.remove(&fixtures().join("color.jpg"));
        assert!(v.current(true).unwrap().ends_with("color.png"));
        assert!(v.preview_or_thumbnail(500., 300.).is_none());
    }
}

#[test]
fn a_decode_error_replaces_the_previous_frame() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["color.jpg", "color.png"] {
        std::fs::copy(fixtures().join(name), dir.path().join(name)).unwrap();
    }
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(dir.path().to_owned()));
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    std::fs::write(dir.path().join("color.png"), b"corrupt").unwrap();
    v.dispatch(Next);
    assert!(v.preview_or_thumbnail(500., 300.).is_some());
    wait_for(&mut v, |v| !v.preview_message().is_empty());
    assert!(v.preview_or_thumbnail(500., 300.).is_none());
}

#[test]
fn pending_preview_ignores_transforms_until_the_first_frame() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(RotateRight);
    v.dispatch(Zoom(2.));
    wait_for(&mut v, |v| v.preview(500., 300.).is_some());
    let card = v.preview(500., 300.).unwrap();
    assert_eq!((card.w, card.h), (128., 96.));
}

#[test]
fn boundary_messages_expire_in_the_preview_and_clear_on_navigation() {
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(fixtures().join("color.bmp")));
    wait_for(&mut v, |v| !v.busy());
    let normal = v.status(true);
    let gallery = v.status(false);
    v.dispatch(Previous);
    assert_eq!(v.status(true), "已经是第一张");
    assert_eq!(v.status(false), gallery);
    assert!(v.busy());
    let start = Instant::now();
    v.tick_at(start + Duration::from_secs(1), false);
    assert_eq!(v.status(true), "已经是第一张");
    assert!(v.tick_at(start + Duration::from_secs(2), false).preview);
    assert_eq!(v.status(true), normal);
    assert!(!v.busy());
    v.dispatch(Next);
    assert_eq!(v.status(true), "已经是最后一张");
    v.dispatch(First);
    assert_ne!(v.status(true), "已经是最后一张");
}

#[test]
fn orientation_changes_preserve_the_frame_kind() {
    for (file, still) in [("color.png", true), ("color.gif", false)] {
        let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
        v.dispatch(Open(fixtures().join(file)));
        wait_for(&mut v, |v| v.preview(500., 300.).is_some());
        let mut previous = v.preview(500., 300.).unwrap().image.unwrap();
        assert_eq!(previous.still, still);
        for action in [RotateRight, FlipH, RotateLeft, FlipV] {
            v.dispatch(action);
            let image = v.preview(500., 300.).unwrap().image.unwrap();
            assert_ne!(image.id, previous.id);
            assert_eq!(image.still, still, "{file}");
            previous = image;
        }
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
fn wheel_navigation_accumulates_one_notch_in_the_same_direction() {
    let mut v = gallery();
    v.dispatch(Preview(1));
    for delta in [30., -30.] {
        v.dispatch(Wheel(delta));
        assert!(v.current(true).unwrap().ends_with("color.gif"));
    }
    v.dispatch(Wheel(-30.));
    assert!(v.current(true).unwrap().ends_with("color.bmp"));
}

#[test]
fn wheel_can_reverse_immediately_without_reusing_an_old_partial_gesture() {
    let mut wheel = PageWheel::default();
    let now = Instant::now();
    assert_eq!(wheel.turn(60., now), Some(Next));
    assert_eq!(wheel.turn(60., now), None);
    assert_eq!(wheel.turn(-60., now), Some(Previous));
    assert_eq!(wheel.turn(30., now), None);
    let later = now + Duration::from_secs(1);
    assert_eq!(wheel.turn(30., later), None);
    assert_eq!(wheel.turn(30., later), Some(Next));
}

#[test]
fn wheel_turns_the_page_after_fitting_to_a_fractional_height() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(80., 51.2).is_some());
    v.dispatch(Wheel(60.));
    assert!(v.current(true).unwrap().ends_with("color.gif"));
}

#[test]
fn preview_uses_the_full_canvas_even_in_a_resizable_window() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(110., 120.).is_some());
    for (maximized, fullscreen) in [(false, false), (true, false), (false, true), (false, false)] {
        v.geometry(true).maximized = maximized;
        v.geometry(true).fullscreen = fullscreen;
        for (action, margin) in [(Fit, 2.), (FitWidth, 0.)] {
            v.dispatch(action);
            let card = v.preview(110., 120.).unwrap();
            assert_eq!((card.x, card.w), (margin, 110. - 2. * margin));
        }
    }
}

#[test]
fn drag_reverses_at_the_edge_before_the_next_paint() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(78., 52.).is_some());
    v.dispatch(Original);
    v.dispatch(Pan(500., 500.));
    v.dispatch(Pan(-7., -9.));
    let card = v.preview(78., 52.).unwrap();
    assert_eq!((card.x, card.y), (-7., -9.));
}

#[test]
fn pointer_zoom_preserves_both_coordinates_and_keyboard_zoom_uses_the_center() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(78., 52.).is_some());
    for (action, expected) in [
        (ZoomAt(2., [29., 18.]), (-15., -14.)),
        (ToggleFit([29., 18.]), (-15., -14.)),
        (Zoom(2.), (-25., -22.)),
    ] {
        v.dispatch(Fit);
        v.dispatch(action);
        let card = v.preview(78., 52.).unwrap();
        assert_eq!((card.w, card.h), (128., 96.));
        assert_eq!((card.x, card.y), expected);
    }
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
fn preview_keeps_navigation_and_playback_when_groups_collapse() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    for width in [420., 539., 540., 1200.] {
        for playing in [false, true] {
            if playing {
                v.dispatch(Slideshow);
            }
            let bar = v.toolbar(true, width);
            let context = v.menu(Menu::Context, true);
            for action in [Slideshow, Next, Previous, Close] {
                assert_eq!(
                    bar.iter()
                        .filter(|t| t.command == Command::Run(action.clone()))
                        .count(),
                    1
                );
            }
            for (menu, action) in [
                (Menu::Orientation, RotateRight),
                (Menu::Display, FitWidth),
                (Menu::Interval, CustomInterval),
            ] {
                assert!(context.iter().any(|t| t.command == Command::Show(menu)));
                assert!(
                    v.menu(menu, true)
                        .iter()
                        .any(|t| t.command == Command::Run(action.clone()))
                );
            }
            let visible = |action: Action| {
                bar.iter()
                    .any(|t| t.command == Command::Run(action.clone()))
            };
            assert_eq!(visible(RotateLeft), visible(RotateRight));
            assert_eq!(visible(Fit), visible(FitWidth));
            assert_eq!(visible(Original), visible(FitWidth));
            if width >= 1200. {
                assert!(
                    visible(Fullscreen) && visible(Reveal) && visible(RotateLeft) && visible(Fit)
                );
            }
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
    assert_eq!(
        Menu::shortcut("O", true, false, true, false),
        Some(Menu::Recent)
    );
    assert!(!v.key("o", true, false, true, false));
    assert!(matches!(v.catalog.state, State::Ready(_)));
    assert!(Menu::shortcut("O", true, true, true, false).is_none());
    let items = v.menu(Menu::Recent, false);
    assert_eq!(
        Menu::Recent.numbered("1", &items),
        Some(Command::Run(Open(fixtures())))
    );
    let intervals = v.menu(Menu::Interval, true);
    assert_eq!(intervals.len(), 10);
    for seconds in [1, 2, 3, 5, 10, 15, 30, 60] {
        assert!(
            intervals
                .iter()
                .any(|t| t.enabled && t.command == Command::Run(Interval(seconds)))
        );
    }
    v.dispatch(Interval(15));
    assert!(
        v.menu(Menu::Interval, true)
            .iter()
            .any(|t| t.label.starts_with('✓') && t.command == Command::Run(Interval(15)))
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
        let updates = v.tick(false);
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
        tabs in 1usize..=5,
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
            Navigation::Activate(focused.clone())
        } else {
            Navigation::Dismiss
        };
        let key = if space { "space" } else { "enter" };
        prop_assert_eq!(navigate_focused(&resized, None, Some(focused), key, false), expected);
    });
}

#[test]
fn invalid_focus_does_not_activate_the_first_item() {
    let mut viewer = gallery();
    viewer.dispatch(Preview(0));
    let bar = viewer.toolbar(true, 420.);
    for command in [Command::Run(Previous), Command::Label, Command::Run(Choose)] {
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
    let recent = viewer.menu(Menu::Recent, false);
    assert_eq!(
        navigate_controls(&recent, Some(Menu::Recent), None, "enter", false),
        Navigation::Activate(Command::Run(Open(fixtures())))
    );
}

#[test]
fn keyboard_shift_does_not_trigger_plain_shortcuts() {
    use proptest::prelude::*;
    let session = std::cell::RefCell::new(gallery());
    proptest!(|(start in 0usize..5, preview in any::<bool>())| {
        let mut viewer = session.borrow_mut();
        viewer.dispatch(Close);
        viewer.dispatch(Select(Some(start)));
        let keys = if preview {
            viewer.dispatch(Preview(start));
            ["H", "L", "Q", "F", "F11", "F5", "Delete", "F1"]
        } else {
            ["Left", "Right", "Home", "End", "Return", "Space", "Delete", "F1"]
        };
        let initial = viewer.current(preview).unwrap().to_owned();
        for key in keys {
            prop_assert!(!viewer.key(key, false, true, false, preview), "Shift+{}", key);
            prop_assert_eq!(viewer.current(preview), Some(initial.as_path()));
            prop_assert_eq!(viewer.has_preview(), preview);
            prop_assert!(!viewer.fullscreen());
            prop_assert!(viewer.dialog().is_none());
        }
    });
}

#[test]
fn keyboard_navigation_respects_boundaries_and_fullscreen() {
    use proptest::prelude::*;
    let session = std::cell::RefCell::new(gallery());
    let inputs = (0usize..10, any::<bool>(), any::<bool>(), any::<bool>());
    proptest!(|(start in 0usize..5, initial in any::<bool>(), keys in prop::collection::vec(inputs, 1..25))| {
        let mut viewer = session.borrow_mut();
        viewer.dispatch(Close);
        viewer.geometry(true).fullscreen = initial;
        viewer.dispatch(Preview(start));
        let mut index = start;
        let mut full = initial;
        for (k, ctrl, shift, alt) in keys {
            let key = ["home", "end", "left", "backspace", "h", "right", "space", "l", "f11", "escape"][k];
            let modified = matches!(key, "home" | "end" | "left" | "backspace" | "right" | "space" | "escape");
            prop_assert!(viewer.key(key, modified && ctrl, modified && shift, modified && alt, true));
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

#[test]
fn trash_confirmation_is_modal_and_rechecks_the_target() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sample.png");
    std::fs::copy(fixtures().join("color.png"), &path).unwrap();
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(path.clone()));
    v.dispatch(Trash);
    assert_eq!(
        v.dialog().unwrap().buttons(),
        [(true, "移到回收站"), (false, "取消")]
    );
    v.dispatch(Close);
    assert!(v.dialog().is_none());
    v.dispatch(Respond(true));
    assert!(path.exists());

    v.dispatch(Open(path.clone()));
    v.dispatch(Trash);
    assert!(v.dialog_key(false, "tab"));
    assert!(!v.dialog().unwrap().alternate);
    assert!(v.key("Return", false, false, false, true));
    assert!(v.dialog().is_none());
    assert!(path.exists());

    v.dispatch(Trash);
    v.dispatch(SetTheme(Theme::Dark));
    assert_eq!(v.theme(), Theme::Light);
    v.dialog_key(true, "tab");
    assert!(v.dialog().unwrap().alternate);
    v.dialog_key(true, "escape");
    assert!(v.dialog().is_none());
    assert!(path.exists());

    v.dispatch(Trash);
    // 模拟对话框开启后原目标已失效。
    v.preview = None;
    v.dispatch(Respond(true));
    assert!(path.exists());
    assert!(v.status(false).contains("已取消"));
}

#[test]
fn switching_themes_preserves_gallery_and_preview_state() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    wait_for(&mut v, |v| v.preview(900., 480.).is_some());
    assert_eq!(v.zoom_label(), "100%");
    v.dispatch(Zoom(1.2));
    let image = v.preview(900., 480.).unwrap().image.unwrap().id;
    let selected = v.current(false).unwrap().to_owned();
    for theme in Theme::ALL {
        v.dispatch(SetTheme(theme));
        assert_eq!(v.theme(), theme);
        assert_eq!(v.current(false), Some(selected.as_path()));
        assert_eq!(v.current(true), Some(selected.as_path()));
        assert_eq!(v.preview(900., 480.).unwrap().image.unwrap().id, image);
        assert_eq!(v.zoom_label(), "120%");
        for preview in [false, true] {
            let options = v.menu(Menu::Themes, preview);
            assert_eq!(options.len(), 4);
            let checked: Vec<_> = options
                .iter()
                .filter(|t| t.checked)
                .map(|t| t.command.clone())
                .collect();
            assert_eq!(checked, [Command::Run(SetTheme(theme))]);
        }
    }
}

#[test]
fn help_is_keyboard_only_in_both_windows() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    for preview in [false, true] {
        for menu in [Menu::Background, Menu::Context] {
            assert!(
                !v.menu(menu, preview)
                    .iter()
                    .any(|t| matches!(t.command, Command::Run(Help(_))))
            );
        }
        for key in ["F1", "/"] {
            assert!(!v.key(key, false, false, false, preview));
            assert!(v.dialog().is_none());
        }
        for (key, shift) in [
            ("?", false),
            ("question", true),
            ("Questionmark", true),
            ("/", true),
            ("Slash", true),
        ] {
            assert!(!v.key(key, true, shift, false, preview));
            assert!(!v.key(key, false, shift, true, preview));
            assert!(v.dialog().is_none());
            assert!(v.key(key, false, shift, false, preview));
            assert_eq!(v.dialog().unwrap().preview, preview);
            v.dialog_key(preview, "escape");
        }
    }
}

#[test]
fn help_handles_keys_only_in_its_own_window() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    assert!(v.key("?", false, true, false, true));
    let help = v.dialog().unwrap();
    assert_eq!(help.title(), "快捷键");
    assert!(help.rows().unwrap().all(|(scope, _, _)| scope != "图库"));
    v.key("Escape", false, false, false, false);
    assert!(v.dialog().is_some());
    v.key("Return", false, false, false, true);
    assert!(v.dialog().is_none());
    assert!(v.current(true).unwrap().ends_with("color.bmp"));
}

#[test]
fn themes_survive_repeated_selections_and_settings_roundtrips() {
    use proptest::prelude::*;
    proptest!(|(choices in prop::collection::vec(0usize..4, 1..32), initial in any::<bool>())| {
        let mut settings = Settings { dark: Some(initial), ..Settings::default() };
        let mut dark = initial;
        for choice in choices {
            let theme = Theme::ALL[choice];
            settings.set_theme(theme);
            if !theme.is_classic() { dark = theme == Theme::Dark; }
            let saved = serde_json::to_vec(&settings).unwrap();
            settings = serde_json::from_slice(&saved).unwrap();
            prop_assert_eq!(settings.theme(), theme);
            prop_assert_eq!(settings.dark, Some(dark));
        }
    });
}

#[test]
fn night_mode_restores_the_last_light_theme_after_restart() {
    use proptest::prelude::*;
    proptest!(|(events in prop::collection::vec(0usize..6, 1..50))| {
        let mut settings = Settings::default();
        settings.system_theme_changed(false);
        let mut daylight = Theme::Light;
        let mut active = daylight;
        let mut night = false;
        for event in events {
            if let Some(&theme) = Theme::ALL.get(event) {
                settings.set_theme(theme);
                active = theme;
                if !theme.is_dark() { daylight = theme; }
            } else {
                let dark = event == 5;
                settings.system_theme_changed(dark);
                if night != dark {
                    active = if dark { Theme::Dark } else { daylight };
                    night = dark;
                }
            }
            let saved = serde_json::to_vec(&settings).unwrap();
            settings = serde_json::from_slice(&saved).unwrap();
            settings.system_theme_changed(night);
            prop_assert_eq!(settings.theme(), active);
        }
        settings.system_theme_changed(true);
        settings.system_theme_changed(false);
        prop_assert_eq!(settings.theme(),daylight);
    });
}

#[test]
fn night_mode_honors_classic_preferences_when_qt_already_switched_back() {
    for theme in [Theme::Xp, Theme::Mac] {
        let mut settings = Settings::default();
        settings.set_theme(theme);
        settings.system_theme_changed(true);
        assert_eq!(settings.theme(), Theme::Dark);
        settings.dark = Some(false);
        settings.system_theme_changed(false);
        assert_eq!(settings.theme(), theme);
        assert_eq!(settings.classic_theme, Some(theme));
    }
}

#[test]
fn invalid_classic_theme_keeps_shared_preferences() {
    for classic in ["null", "42", r#""unknown""#, r#""light""#] {
        let json =
            format!(r#"{{"dark":true,"classic_theme":{classic},"preview":{{"seconds":1.25}}}}"#);
        let settings: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(settings.theme(), Theme::Dark);
        assert_eq!(settings.preview.seconds, 1.25);
    }
}

#[test]
fn custom_slide_interval_accepts_milliseconds_and_rejects_invalid_input() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    for (value, seconds) in [("0.1", 0.1), ("1.125", 1.125), ("60", 60.)] {
        v.dispatch(CustomInterval);
        for key in value.chars() {
            v.dialog_key(true, &key.to_string());
        }
        v.dialog_key(true, "enter");
        assert!(v.dialog().is_none());
        assert_eq!(v.settings.preview.seconds, seconds);
    }
    for value in ["0", "NaN", "61", "0.099", ""] {
        v.dispatch(CustomInterval);
        v.set_interval_input(value);
        v.dispatch(Respond(true));
        assert!(v.dialog().is_some());
        v.dialog_key(true, "escape");
        assert_eq!(v.settings.preview.seconds, 60.);
    }
}

#[test]
fn gallery_navigation_reserves_only_the_scrollbar() {
    let mut v = gallery();
    for (width, expected) in [
        (440., "color.bmp"),
        (449., "color.bmp"),
        (450., "color.gif"),
    ] {
        v.gallery(width, 240.);
        v.key("Home", false, false, false, false);
        v.key("Right", false, false, false, false);
        assert!(v.current(false).unwrap().ends_with(expected));
        assert_eq!(v.status(false), "fixtures · 5 张图片");
        assert!(v.status_detail(false).starts_with(expected));
    }
}

#[test]
fn gallery_help_and_sort_are_reachable_and_trash_defaults_to_cancel() {
    let mut v = gallery();
    let toolbar = v.toolbar(false, 440.);
    assert_eq!(toolbar.len(), 1);
    assert_eq!(toolbar[0].command, Command::Label);
    assert_eq!(toolbar[0].label, "ImageViewer");
    let menu = v.menu(Menu::Background, false);
    assert_eq!(menu.last().unwrap().command, Command::Run(ClearCache));
    assert!(menu.iter().any(|t| t.command == Command::Show(Menu::Sort)));
    assert_eq!(
        navigate_controls(&menu, Some(Menu::Background), Some(3), "right", false),
        Navigation::Activate(Command::Show(Menu::Themes))
    );
    assert!(v.key("?", false, false, false, false));
    let rows: Vec<_> = v.dialog().unwrap().rows().unwrap().collect();
    assert!(rows.contains(&("图库", "打开图片或文件夹", "Ctrl+O")));
    assert!(rows.contains(&("预览", "幻灯片", "F5")));
    assert!(rows.contains(&("通用", "打开右键菜单", "Shift+F10")));
    assert!(rows.contains(&("通用", "显示快捷键", "?")));
    v.dialog_key(false, "escape");
    v.dispatch(Select(Some(0)));
    v.dispatch(TrashSelection);
    assert!(!v.dialog().unwrap().alternate);
    v.dialog_key(false, "left");
    assert!(v.dialog().unwrap().alternate);
    v.dialog_key(false, "right");
    assert!(!v.dialog().unwrap().alternate);
    v.dialog_key(false, "escape");
    assert!(v.current(false).unwrap().ends_with("color.bmp"));
}

#[test]
fn stale_recent_entries_do_not_steal_the_first_shortcut() {
    let tmp = tempfile::tempdir().unwrap();
    let mut v = gallery();
    v.dispatch(Open(tmp.path().to_owned()));
    tmp.close().unwrap();
    let items = v.menu(Menu::Recent, false);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].command, Command::Run(Open(fixtures())));
    assert!(v.key("1", false, false, true, false));
    wait_for(&mut v, |v| v.gallery(1200., 800.).len() == 5);
    v.dispatch(Preview(1));
    assert!(!v.key("1", false, false, true, true));
    assert!(!v.key("1", true, false, true, false));
}

#[test]
fn preview_scroll_keys_move_the_image_and_stop_at_its_edges() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(Original);
    wait_for(&mut v, |v| v.preview(64., 40.).is_some());
    for (key, y) in [
        ("down", -30.),
        ("up", -28.),
        ("pagedown", -56.),
        ("pageup", -26.),
    ] {
        assert!(v.key(key, false, false, false, true));
        assert_eq!(v.preview(64., 40.).unwrap().y, y);
        assert!(v.current(true).unwrap().ends_with("color.bmp"));
    }
}

#[test]
fn selected_size_follows_external_changes_without_resorting_the_gallery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    std::fs::copy(fixtures().join("color.png"), &path).unwrap();
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(dir.path().to_owned()));
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    v.dispatch(Select(Some(0)));
    let before = v.status_detail(false);
    v.dispatch(Select(None));
    assert!(v.status_detail(false).is_empty());
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(2048)
        .unwrap();
    v.dispatch(Select(Some(0)));
    assert_ne!(v.status_detail(false), before);
    assert!(v.status_detail(false).ends_with("2.0 KB"));
}

#[test]
fn missing_trash_target_reports_failure_in_the_owning_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    std::fs::copy(fixtures().join("color.png"), &path).unwrap();
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(path.clone()));
    v.dispatch(Trash);
    std::fs::remove_file(&path).unwrap();
    v.dispatch(Respond(true));
    let failure = v.dialog().unwrap();
    assert!(failure.preview);
    assert_eq!(failure.title(), "移到回收站失败");
    assert!(failure.body().contains("photo.png"));
    assert_eq!(failure.buttons().len(), 1);
    assert!(v.key("Enter", false, false, false, true));
    assert!(v.dialog().is_none());
    assert_eq!(v.current(true), Some(path.as_path()));
}

#[test]
fn panorama_panning_and_flip_show_the_correct_source_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strip.png");
    let red = image::Rgba([255, 0, 0, 255]);
    let blue = image::Rgba([0, 0, 255, 255]);
    image::RgbaImage::from_fn(18000, 4, |x, _| if x < 9000 { red } else { blue })
        .save(&path)
        .unwrap();
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(path));
    v.dispatch(Original);
    wait_for(&mut v, |v| v.preview(310., 80.).is_some());
    let sample = |v: &mut Viewer| {
        let card = v.preview(310., 80.).unwrap();
        let image = card.image.unwrap();
        assert!((310..=566).contains(&image.pixels.width()));
        assert_eq!(image.pixels.height(), 4);
        *image.pixels.get_pixel((155. - card.x).round() as u32, 2)
    };
    let mut textures = std::collections::HashSet::new();
    for _ in 0..32 {
        v.dispatch(Pan(1., 0.));
        let card = v.preview(310., 80.).unwrap();
        textures.insert(card.image.unwrap().id);
        assert_eq!(sample(&mut v), red);
    }
    assert!(textures.len() <= 3, "{}", textures.len());
    v.dispatch(Pan(5000., 0.));
    assert_eq!(sample(&mut v), red);
    v.dispatch(Pan(-10000., 0.));
    assert_eq!(sample(&mut v), blue);
    v.dispatch(FlipH);
    v.dispatch(Pan(-5000., 0.));
    assert_eq!(sample(&mut v), red);
    v.dispatch(Fit);
    let fitted = v.preview(310., 80.).unwrap();
    assert_eq!(fitted.image.unwrap().pixels.width(), 8192);
    v.dispatch(RotateRight);
    v.dispatch(Original);
    v.dispatch(Pan(0., -5000.));
    let card = v.preview(310., 80.).unwrap();
    let rotated = card.image.unwrap();
    assert_eq!(rotated.pixels.width(), 4);
    assert_eq!(
        *rotated.pixels.get_pixel(2, (40. - card.y).round() as u32),
        red
    );
}

#[test]
fn recent_menu_numbers_folders_then_files_and_drops_missing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.png");
    std::fs::File::create(&file).unwrap();
    let mut viewer = gallery();
    viewer.settings.remember(&file, false);
    let groups = || viewer.menu(Menu::Recent, false);
    let items = groups();
    assert_eq!(items.len(), 2);
    assert_eq!(
        Menu::Recent.numbered("1", &items),
        Some(Command::Run(Open(fixtures())))
    );
    assert_eq!(
        Menu::Recent.numbered("2", &items),
        Some(Command::Run(Open(file.clone())))
    );
    std::fs::remove_file(file).unwrap();
    assert_eq!(groups(), items[..1]);
}

#[test]
fn gallery_feedback_times_match_the_action() {
    let mut v = gallery();
    for (action, seconds) in [
        (None, 2),
        (Some(ClearCache), 3),
        (Some(Open(PathBuf::new())), 4),
    ] {
        if let Some(action) = action {
            v.dispatch(action);
        } else {
            v.copied_path(false);
        }
        let now = Instant::now();
        let message = v.status(false);
        v.tick_at(now + Duration::from_secs(seconds - 1), false);
        assert_eq!(v.status(false), message);
        v.tick_at(now + Duration::from_secs(seconds), false);
        assert_ne!(v.status(false), message);
    }
}

#[test]
fn copy_feedback_stays_in_the_originating_window() {
    let mut viewer = gallery();
    viewer.dispatch(Preview(0));
    wait_for(&mut viewer, |v| v.preview(300., 80.).is_some());
    let preview_status = viewer.status(true);
    viewer.copied_path(false);
    assert_eq!(viewer.status(false), "已复制图片路径");
    assert_eq!(viewer.status(true), preview_status);
    viewer.dispatch(Loop);
    assert_eq!(viewer.status(false), "已复制图片路径");
    viewer.copied_path(true);
    assert_eq!(viewer.status(true), "已复制图片路径");
}

#[test]
fn only_opening_an_image_reactivates_an_existing_preview() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    assert!(!v.take_preview_focus());
    v.dispatch(Next);
    assert!(!v.take_preview_focus());
    v.dispatch(Preview(4));
    assert!(v.take_preview_focus());
    assert!(!v.take_preview_focus());
    v.dispatch(Open(fixtures().join("color.png")));
    assert!(v.take_preview_focus());
    v.dispatch(Open(fixtures()));
    assert!(!v.take_preview_focus());
    v.dispatch(Open(fixtures().join("missing.png")));
    assert!(!v.take_preview_focus());
    v.dispatch(Recent(1));
    assert!(v.take_preview_focus());
    v.dispatch(Close);
    assert!(!v.take_preview_focus());
}

#[test]
fn keyboard_context_always_offers_the_window_menu() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(SelectContext(2));
    for preview in [false, true] {
        let menu = Menu::shortcut("F10", false, true, false, preview).unwrap();
        assert!(
            v.menu(menu, preview)
                .iter()
                .any(|t| t.command == Command::Show(Menu::Themes))
        );
    }
    let tools = v.toolbar(false, 420.);
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].command, Command::Label);
    assert_eq!(
        tools[1].command,
        Command::Copy(Some(fixtures().join("color.jpg")))
    );
}

#[test]
fn context_menu_commands_keep_the_original_photo_during_navigation() {
    use proptest::prelude::*;
    let session = std::cell::RefCell::new(gallery());
    proptest!(|(target in 0usize..5, navigation in prop::collection::vec(0usize..5, 1..10))| {
        let mut v = session.borrow_mut();
        v.dispatch(SelectContext(target));
        let path = v.current(false).unwrap().to_owned();
        let expected = [Command::Run(PreviewPath(path.clone())), Command::Copy(Some(path.clone())),
                        Command::Run(RevealPath(path.clone())), Command::Run(TrashPath(path))];
        for selection in navigation {
            v.dispatch(Select(Some(selection)));
            let commands = v.menu(Menu::Context, false).into_iter().map(|tool| tool.command);
            prop_assert!(commands.eq(expected.iter().cloned()));
        }
    });
}

#[test]
fn gallery_menu_keeps_the_clicked_file_when_preview_advances() {
    let mut v = gallery();
    v.dispatch(Preview(0));
    v.dispatch(SelectContext(2));
    let items = v.menu(Menu::Context, false);
    v.dispatch(Next);
    assert!(v.current(false).unwrap().ends_with("color.gif"));
    let refreshed = v.menu(Menu::Context, false);
    assert_eq!(items, refreshed);
    let Command::Run(trash) = items[3].command.clone() else {
        panic!()
    };
    v.dispatch(trash.clone());
    assert!(v.dialog().unwrap().body().contains("color.jpg"));
    v.dispatch(Respond(false));
    let Command::Run(open) = items[0].command.clone() else {
        panic!()
    };
    v.dispatch(open);
    assert!(v.current(true).unwrap().ends_with("color.jpg"));
    v.remove(&fixtures().join("color.jpg"));
    v.dispatch(trash);
    assert!(v.dialog().is_none());
}

#[test]
fn sorting_a_missing_directory_preserves_the_gallery_and_selection() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("first.png");
    std::fs::copy(fixtures().join("color.png"), &path).unwrap();
    let mut v = Viewer::with_settings(Settings::default(), None).unwrap();
    v.dispatch(Open(folder.path().into()));
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    v.dispatch(Select(Some(0)));
    folder.close().unwrap();
    v.dispatch(Reverse);
    assert_eq!(v.current(false), Some(path.as_path()));
    assert!(v.status(false).contains("路径不存在"));
    assert_eq!(v.gallery(400., 400.).len(), 1);
}

#[test]
fn resort_uses_gallery_folder_without_reordering_history() {
    let mut v = gallery();
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("second.png");
    std::fs::copy(fixtures().join("color.png"), &path).unwrap();
    v.dispatch(Open(path));
    assert_eq!(v.settings.last_dir, other.path());
    let before: Vec<_> = v.settings.recent().cloned().collect();
    v.dispatch(Reverse);
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    assert_eq!(v.settings.last_dir, fixtures());
    assert!(v.settings.recent().eq(&before));
}

#[test]
fn chooser_only_updates_history_on_confirmation() {
    use crate::picker::Pick as Input;
    let dir = tempfile::tempdir().unwrap();
    let album = dir.path().join("旅行相册");
    std::fs::create_dir(&album).unwrap();
    let image = album.join("山景.JPG");
    std::fs::copy(fixtures().join("color.jpg"), &image).unwrap();
    let mut v = Viewer::with_settings(
        Settings {
            last_dir: dir.path().to_owned(),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let loaded = |v: &mut Viewer| {
        v.dialog()
            .and_then(Dialog::picker)
            .is_some_and(|p| !p.busy())
    };
    assert_eq!(
        v.menu(Menu::Background, false)[0].command,
        Command::Run(Choose)
    );
    for shift in [false, true] {
        assert!(v.key("o", true, shift, false, false));
        wait_for(&mut v, loaded);
        v.dispatch(Pick(Input::Click(0)));
        v.dispatch(Pick(Input::Click(0)));
        wait_for(&mut v, loaded);
        assert!(
            v.dialog()
                .unwrap()
                .picker()
                .unwrap()
                .rows()
                .next()
                .unwrap()
                .label
                .ends_with("山景.JPG")
        );
        v.dialog_key(false, "escape");
        assert!(v.settings.recent().next().is_none());
        assert_eq!(v.settings.last_dir, dir.path());
        assert!(!v.has_preview());
    }
    v.dispatch(Choose);
    wait_for(&mut v, loaded);
    v.dialog_key(false, "home");
    v.dialog_key(false, "enter");
    wait_for(&mut v, |v| matches!(v.catalog.state, State::Ready(_)));
    assert_eq!(v.catalog.root, album);
    assert_eq!(v.settings.last_dir, album);
    v.dispatch(Choose);
    wait_for(&mut v, loaded);
    v.dialog_key(false, "end");
    v.dispatch(Respond(true));
    assert_eq!(v.current(true), Some(image.as_path()));
    assert_eq!(v.settings.images, [image]);
    assert_eq!(v.settings.folders, [album]);
}

proptest::proptest! {
    #[test]
    fn page_wheel_counts_direction_changes_and_cooldown(
        events in proptest::collection::vec((-120i32..=120, 0u64..=500, proptest::bool::ANY), 1..80),
    ) {
        let mut wheel = PageWheel::default();
        let start = Instant::now();
        let (mut t, mut pending, mut previous_motion) = (0, 0i32, 0);
        let mut allowed = [0, 0];
        for (dy, delay, reset) in events {
            t += delay;
            if reset { wheel.reset_motion(); pending = 0; }
            let mut expected = None;
            let direction = usize::from(dy > 0);
            if pending * dy < 0 || t - previous_motion >= 400 { pending = 0; }
            if t >= allowed[direction] && dy != 0 {
                previous_motion = t;
                pending += dy;
                if pending.abs() >= 60 {
                    expected = Some(if pending > 0 { Next } else { Previous });
                    pending = 0;
                    allowed = [0, 0];
                    allowed[direction] = t + 150;
                }
            }
            proptest::prop_assert_eq!(wheel.turn(dy as f32, start + Duration::from_millis(t)), expected);
        }
    }
}

#[test]
#[ignore = "仅手动运行相邻图片往返切换基准"]
fn revisit_previews() {
    let dir = tempfile::tempdir().unwrap();
    for n in [0, 1] {
        let pixels =
            image::RgbaImage::from_fn(1920, 1080, |x, y| image::Rgba([n, x as u8, y as u8, 255]));
        pixels
            .save(dir.path().join(format!("revisit-{n}.png")))
            .unwrap();
    }
    let mut viewer = Viewer::with_settings(Settings::default(), None).unwrap();
    viewer.dispatch(Open(dir.path().into()));
    wait_for(&mut viewer, |v| matches!(v.catalog.state, State::Ready(_)));
    let mut show = |i| {
        viewer.dispatch(if !viewer.has_preview() {
            Preview(0)
        } else if i == 0 {
            Previous
        } else {
            Next
        });
        let start = Instant::now();
        loop {
            viewer.tick(false);
            if let Some(card) = viewer.preview(1920., 1080.) {
                let pixels = card.image.unwrap().pixels;
                assert_eq!(pixels.dimensions(), (1920, 1080));
                assert_eq!(pixels[(10, 20)].0, [i, 10, 20, 255]);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
    };
    show(0);
    show(1);
    let start = Instant::now();
    for i in 0..10 {
        show(i % 2);
    }
    println!("10 次切换至像素就绪 {:?}", start.elapsed());
}

#[test]
fn revisiting_a_static_preview_shares_the_unmodified_pixels_and_checks_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.bmp");
    let save = |width, red| {
        RgbaImage::from_pixel(width, 3, image::Rgba([red, 0, 0, 255]))
            .save(&path)
            .unwrap();
    };
    save(2, 70);
    let mut viewer = Viewer::with_settings(Settings::default(), None).unwrap();
    let show = |viewer: &mut Viewer| {
        viewer.dispatch(Open(path.clone()));
        wait_for(viewer, |v| v.preview(100., 100.).is_some());
        viewer.preview(100., 100.).unwrap().image.unwrap().pixels
    };
    let first = show(&mut viewer);
    viewer.dispatch(RotateLeft);
    assert_eq!(
        viewer
            .preview(100., 100.)
            .unwrap()
            .image
            .unwrap()
            .pixels
            .dimensions(),
        (3, 2)
    );
    let again = show(&mut viewer);
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(again.dimensions(), (2, 3));
    viewer.dispatch(ClearCache);
    assert!(!Arc::ptr_eq(&first, &show(&mut viewer)));
    let before_close = show(&mut viewer);
    viewer.dispatch(Close);
    assert!(!Arc::ptr_eq(&before_close, &show(&mut viewer)));
    save(4, 123);
    let replacement = show(&mut viewer);
    assert_eq!(replacement.dimensions(), (4, 3));
    assert_eq!(replacement[(0, 0)][0], 123);
    std::fs::write(&path, b"corrupt").unwrap();
    viewer.dispatch(Open(path.clone()));
    wait_for(&mut viewer, |v| !v.preview_message().is_empty());
    assert!(viewer.preview(100., 100.).is_none());
    save(6, 90);
    assert_eq!(show(&mut viewer).dimensions(), (6, 3));
}

#[test]
fn loading_shows_only_a_matching_thumbnail_until_the_full_frame_arrives() {
    let mut v = gallery();
    wait_for(&mut v, |v| v.gallery(1200., 800.)[0].image.is_some());
    let photo = &v.catalog.photos()[0];
    let mut changed = crate::media::FileVersion::read(&photo.path).unwrap();
    let thumbnail = v.thumbs.preview(photo, changed).unwrap().texture;
    changed.modified += Duration::from_secs(1);
    assert!(v.thumbs.preview(photo, changed).is_none());

    let (resume, blocked) = std::sync::mpsc::channel::<()>();
    let blocked = Arc::new(std::sync::Mutex::new(Some(blocked)));
    let frames = v.decoder.start(&photo.path, None, move || {
        if let Some(receiver) = blocked.lock().unwrap().take() {
            receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    });
    v.preview = Some(super::Preview::new(Source::Gallery, 0, frames));
    wait_for(&mut v, |v| v.preview_or_thumbnail(68., 52.).is_some());
    let card = v.preview_or_thumbnail(68., 52.).unwrap();
    assert!(v.preview(68., 52.).is_none());
    assert_eq!(card.image.unwrap().id, thumbnail.id);
    assert_eq!((card.x, card.y, card.w, card.h), (2., 2., 64., 48.));
    assert!(v.title(true).starts_with("正在打开"));
    resume.send(()).unwrap();
    wait_for(&mut v, |v| v.title(true).starts_with("Viewer -"));
    let full = v.preview_or_thumbnail(68., 52.).unwrap();
    assert_ne!(full.image.unwrap().id, thumbnail.id);
    assert_eq!((full.x, full.y, full.w, full.h), (2., 2., 64., 48.));
}

#[test]
fn full_width_preview_uploads_only_the_visible_rows() {
    let pixels = Arc::new(RgbaImage::from_fn(13, 57, |x, y| {
        image::Rgba([x as u8, y as u8, 0, 255])
    }));
    for rows in [0..1, 5..34, 31..57, 0..57] {
        let picture = Picture {
            rows: rows.clone(),
            ..Picture::new(pixels.clone())
        };
        let expected =
            image::imageops::crop_imm(pixels.as_ref(), 0, rows.start, 13, rows.len() as u32)
                .to_image();
        assert_eq!(picture.height(), expected.height());
        assert_eq!(picture.as_ref(), expected.as_raw());
        assert_eq!(
            picture.as_ref().as_ptr(),
            pixels.as_raw()[rows.start as usize * 52..].as_ptr()
        );
    }
}

#[test]
fn opening_a_selected_tall_photo_keeps_the_gallery_position() {
    let mut v = gallery();
    v.enable_selection_prefetch();
    v.gallery(220., 40.);
    v.dispatch(ScrollTo(10.));
    let selected = v.gallery(220., 40.)[0].index;
    let before = v.viewport;
    v.dispatch(Select(Some(selected)));
    v.dispatch(Preview(selected));
    assert!(v.has_preview());
    v.dispatch(Close);
    v.gallery(220., 40.);
    assert_eq!(v.viewport, before);
    assert_eq!(v.selection, Some(selected));
}

#[test]
fn preparing_a_covered_gallery_preserves_the_pending_scroll() {
    let mut v = gallery();
    v.enable_selection_prefetch();
    v.gallery(300., 140.);
    let before = v.viewport;
    v.dispatch(Preview(0));
    v.dispatch(Last);
    let selected = v.selection.unwrap();
    let deadline = v.selection_due.unwrap();
    v.tick_at(deadline, false);
    assert_eq!(v.viewport, before);
    assert_eq!(v.selection, Some(selected));
    assert!(v.selection_due.is_none());
    assert!(matches!(v.selection_scroll, Some(SelectionScroll::Center)));
    v.dispatch(Close);
    assert!(
        v.gallery(300., 140.)
            .iter()
            .any(|c| c.index == selected && c.selected)
    );
    assert!(v.viewport.top() > before.top());
}
