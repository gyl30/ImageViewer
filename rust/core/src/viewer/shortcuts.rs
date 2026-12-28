//! 图库同时提供预览操作说明，预览只显示当前窗口可用的操作。
pub type Row = (&'static str, &'static str, &'static str);

const GALLERY: &[Row] = &[
    ("图库", "打开文件夹", "Ctrl+O"),
    ("图库", "打开图片", "Ctrl+Shift+O"),
    ("图库", "最近打开", "Ctrl+Alt+O"),
    ("图库", "打开所选图片", "Enter / Space"),
    ("图库", "选择相邻图片", "↑ / ↓ / ← / →"),
    ("图库", "选择首张 / 末张", "Home / End"),
    ("图库", "移到回收站", "Delete"),
    ("图库", "向上 / 向下滚动", "K / J"),
    ("图库", "滚动到顶部 / 底部", "G / Shift+G"),
    ("图库", "打开最近列表中的项目", "Alt+1…9"),
];
const PREVIEW: &[Row] = &[
    (
        "预览",
        "上一张 / 下一张",
        "H / L、← / → 或 Backspace / Space",
    ),
    ("预览", "返回图库", "Q / Esc"),
    ("预览", "放大 / 缩小", "+ / - 或 Ctrl+滚轮"),
    ("预览", "原始大小 / 适应窗口", "双击"),
    ("预览", "适应窗口 / 1:1 / 适应宽度", "Ctrl+0 / 1 / 2"),
    ("预览", "首张 / 末张", "Home / End"),
    (
        "预览",
        "后退 / 前进翻图",
        "鼠标侧键，图片完整显示时可用滚轮",
    ),
    ("预览", "左转 / 右转", "Ctrl+L / Ctrl+R"),
    ("预览", "水平 / 垂直翻转", "Ctrl+H / Ctrl+Shift+H"),
    ("预览", "幻灯片", "F5"),
    ("预览", "全屏", "F11 / F"),
    ("预览", "全屏时显示工具栏", "指针移到屏幕顶端"),
    ("预览", "移到回收站", "Delete"),
];
const COMMON: &[Row] = &[
    ("通用", "复制图片路径", "Ctrl+C"),
    ("通用", "打开右键菜单", "Shift+F10"),
    ("通用", "显示快捷键", "F1"),
];

pub fn rows(preview: bool) -> impl Iterator<Item = Row> {
    let gallery = if preview { &[][..] } else { GALLERY };
    gallery.iter().chain(PREVIEW).chain(COMMON).copied()
}
