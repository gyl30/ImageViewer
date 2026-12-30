use emath::{Rect, pos2, vec2};
use imageviewer_core::{
    catalog::Photo,
    layout::{Key, Layout},
};
use proptest::prelude::*;

fn photos(sizes: &[(u32, u32)]) -> Vec<Photo> {
    sizes
        .iter()
        .map(|&(width, height)| Photo {
            width,
            height,
            path: Default::default(),
            bytes: 0,
        })
        .collect()
}

#[test]
fn empty_gallery_has_no_keyboard_target() {
    let mut layout = Layout::default();
    let viewport = Rect::from_min_size(pos2(0., 0.), vec2(960., 600.));
    layout.update(&[], viewport.width());
    for key in [Key::End, Key::Home, Key::ArrowDown] {
        assert_eq!(layout.neighbor(None, key, viewport), None);
    }
}

proptest! {
    #[test]
    fn incremental_reflow_matches_full_layout_and_linear_visibility(
        sizes in prop::collection::vec((1u32..=8192, 1u32..=8192), 0..96),
        batch in 1usize..=24,
        old_width in 320u16..=2560,
        width in 320u16..=2560,
        height in 180u16..=1440,
        scroll in 0u16..=1000,
    ) {
        let photos = photos(&sizes);
        let mut layout = Layout::default();
        let mut fresh = Layout::default();
        for end in (batch..photos.len()).step_by(batch) {
            layout.update(&photos[..end], old_width.into());
        }
        layout.update(&photos, old_width.into());
        fresh.update(&photos, old_width.into());
        prop_assert_eq!(&layout.cards, &fresh.cards);
        prop_assert_eq!(layout.height, fresh.height);

        let mut resized = Layout::default();
        resized.update(&photos, width.into());
        layout.update(&photos, width.into());
        prop_assert_eq!(&layout.cards, &resized.cards);
        prop_assert_eq!(layout.height, resized.height);
        prop_assert_eq!(layout.cards.len(), sizes.len());

        let top = (layout.height - f32::from(height)).max(0.) * f32::from(scroll) / 1000.;
        let viewport = Rect::from_min_size(pos2(0., top), vec2(width.into(), height.into()));
        let mut visible: Vec<_> = layout.visible(viewport).collect();
        visible.sort_unstable();
        let expected: Vec<_> = layout.cards.iter().enumerate()
            .filter(|(_, rect)| rect.intersect(viewport).is_positive())
            .map(|(i, _)| i).collect();
        prop_assert_eq!(visible, expected);
    }

    #[test]
    fn keyboard_finds_closest_card_in_the_requested_direction(
        sizes in prop::collection::vec((1u32..=8192, 1u32..=8192), 1..96),
        width in 320u16..=2560,
        selection in any::<prop::sample::Index>(),
    ) {
        let viewport = Rect::from_min_size(pos2(0., 0.), vec2(width.into(), 600.));
        let mut layout = Layout::default();
        layout.update(&photos(&sizes), viewport.width());
        let i = selection.index(sizes.len());
        prop_assert_eq!(layout.neighbor(Some(i), Key::Home, viewport), Some(0));
        prop_assert_eq!(layout.neighbor(Some(i), Key::End, viewport), Some(sizes.len() - 1));

        let origin = layout.cards[i].center();
        for key in [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight] {
            // 左右先找相邻列，再比较中心高度。距离相同时允许任一候选。
            let distance = |rect: &Rect| {
                let d = rect.center() - origin;
                let eligible = match key {
                    Key::ArrowUp => d.x == 0. && d.y < 0.,
                    Key::ArrowDown => d.x == 0. && d.y > 0.,
                    Key::ArrowLeft => d.x < 0.,
                    Key::ArrowRight => d.x > 0.,
                    _ => unreachable!(),
                };
                eligible.then_some((d.x.abs(), d.y.abs()))
            };
            let closest = layout.cards.iter().filter_map(distance)
                .min_by(|a, b| a.partial_cmp(b).unwrap());
            let target = layout.neighbor(Some(i), key, viewport);
            prop_assert_eq!(target.is_some(), closest.is_some());
            if let Some(j) = target {
                prop_assert_eq!(distance(&layout.cards[j]), closest);
                let top = layout.reveal(j, viewport);
                let revealed = viewport.translate(vec2(0., top));
                prop_assert!(layout.cards[j].intersect(revealed).is_positive());
            }
        }
    }
}

#[test]
fn stale_selection_waits_for_the_next_layout() {
    let empty = Layout::default();
    assert_eq!(empty.neighbor(Some(0), Key::ArrowUp, Rect::ZERO), None);
}

#[test]
fn extreme_aspect_ratios_keep_a_visible_pixel_at_large_offsets() {
    let mut sizes = vec![(1, 1024); 1001];
    sizes.push((4096, 1));
    let mut layout = Layout::default();
    layout.update(&photos(&sizes), 220.);
    assert!(layout.cards.iter().all(|r| r.is_positive()));
}

proptest! {
    #[test]
    fn collapsed_or_partial_viewports_only_show_intersections(
        left in 0u16..1280, width in 0u16..640,
        top in 0u16..800, height in 0u16..600,
    ) {
        let mut layout = Layout::default();
        layout.update(&photos(&[(4, 3); 32]), 1280.);
        let viewport = Rect::from_min_size(pos2(left.into(), top.into()), vec2(width.into(), height.into()));
        let mut visible = layout.visible(viewport).collect::<Vec<_>>();
        visible.sort_unstable();
        let wanted = layout.cards.iter().enumerate()
            .filter(|(_, r)| r.intersect(viewport).is_positive()).map(|(i, _)| i).collect::<Vec<_>>();
        prop_assert_eq!(&visible, &wanted);
        prop_assert_eq!(layout.anchor(viewport, None).is_some(), !visible.is_empty());
    }
}

#[test]
fn prefetch_tracks_the_nearest_offscreen_card_in_the_scroll_direction() {
    let mut layout = Layout::default();
    let mut sizes = [(1, 1); 12];
    sizes[0] = (1, 8);
    layout.update(&photos(&sizes), 440.);
    let viewport = |top| Rect::from_min_size(pos2(0., top), vec2(440., 200.));

    assert!(layout.prefetch(viewport(0.)).is_empty());
    assert_eq!(layout.prefetch(viewport(20.)), &[2]);
    assert_eq!(layout.prefetch(viewport(20.)), &[2]);
    assert_eq!(layout.visible(viewport(20.)).collect::<Vec<_>>(), [0, 1]);
    assert!(layout.prefetch(viewport(40.)).is_empty());
    assert_eq!(layout.prefetch(viewport(240.)), &[3]);
    assert_eq!(layout.prefetch(viewport(220.)), &[1]);
    assert!(layout.prefetch(viewport(660.)).is_empty());
    layout.update(&photos(&sizes[..2]), 440.);
    assert!(layout.prefetch(viewport(220.)).is_empty());
}

#[test]
fn paging_prefetches_only_new_cards_in_the_next_viewport() {
    let mut layout = Layout::default();
    layout.update(&photos(&[(1, 1); 16]), 440.);
    let viewport = |top| Rect::from_min_size(pos2(0., top), vec2(440., 200.));
    assert!(layout.prefetch(viewport(20.)).is_empty());
    assert_eq!(layout.prefetch(viewport(220.)), &[4, 5]);
    assert_eq!(layout.prefetch(viewport(220.)), &[4, 5]);
    assert!(layout.prefetch(viewport(820.)).is_empty());
    assert!(layout.prefetch(viewport(420.)).is_empty());
    assert_eq!(layout.prefetch(viewport(220.)), &[0, 1]);
}
