//! Qt 和五个 Rust 前端内嵌同一份说明。图库展示全部操作，预览只展示当前可用的操作。
pub type Row = (&'static str, &'static str, &'static str);

pub fn rows(preview: bool) -> impl Iterator<Item = Row> {
    include_str!("../../../../shortcuts.tsv")
        .lines()
        .filter_map(move |line| {
            let (scope, rest) = line.split_once('\t')?;
            let (action, keys) = rest.split_once('\t')?;
            (!preview || scope != "图库").then_some((scope, action, keys))
        })
}

/// 每组仅首行带标题，保留每行的范围供读屏使用。
pub fn grouped(rows: impl Iterator<Item = Row>) -> impl Iterator<Item = (bool, Row)> {
    let mut last = "";
    rows.map(move |row| {
        let first = row.0 != last;
        last = row.0;
        (first, row)
    })
}

pub fn keycaps(keys: &'static str) -> impl Iterator<Item = &'static str> {
    keys.split(" / ")
}

#[test]
fn shortcut_sheet_has_complete_groups_and_unambiguous_keys() {
    let mut headings = Vec::new();
    let mut actions = std::collections::HashSet::new();
    for (first, (scope, action, keys)) in grouped(rows(false)) {
        if first {
            headings.push(scope);
        }
        assert!(!action.is_empty() && actions.insert((scope, action)));
        for key in keycaps(keys) {
            assert!(!key.is_empty() && key.trim() == key && !key.contains('\t'));
        }
    }
    assert_eq!(headings, ["图库", "预览", "缩放与变换", "通用", "鼠标操作"]);
    assert_eq!(
        actions.len(),
        include_str!("../../../../shortcuts.tsv").lines().count()
    );
    let preview = rows(true).collect::<Vec<_>>();
    for (name, keys) in [
        ("适应窗口", "Ctrl+0"),
        ("原始大小", "Ctrl+1"),
        ("适应宽度", "Ctrl+2"),
    ] {
        assert!(preview.contains(&("缩放与变换", name, keys)));
    }
}

mod panel;
pub use panel::{Bounds, Edge, Panel};
