//! 快捷键表由各窗口按可用空间排版。
pub const GALLERY: &[(&str, &str)] = &[
    ("打开文件夹 / 图片", "Ctrl+O / Ctrl+Shift+O"),
    ("最近打开", "Ctrl+Alt+O、Alt+1…9"),
    ("选择图片", "方向键、Home / End"),
    ("打开选择", "Enter / Space"),
    ("滚动", "J / K、G / Shift+G"),
];
pub const PREVIEW: &[(&str, &str)] = &[
    (
        "上一张 / 下一张",
        "H / L、← / →、Backspace / Space、鼠标侧键",
    ),
    ("首张 / 末张", "Home / End"),
    ("返回图库", "Q / Esc"),
    ("放大 / 缩小", "+ / -、Ctrl+滚轮"),
    ("翻图 / 滚动画面", "滚轮，图片完整显示时翻图"),
    ("原始大小 / 适应窗口", "双击"),
    ("适应窗口 / 1:1 / 适应宽度", "Ctrl+0 / Ctrl+1 / Ctrl+2"),
    ("左转 / 右转", "Ctrl+L / Ctrl+R"),
    ("水平 / 垂直翻转", "Ctrl+H / Ctrl+Shift+H"),
    ("幻灯片", "F5"),
    ("全屏", "F11 / F，鼠标移到顶部显示工具栏"),
];
pub const COMMON: &[(&str, &str)] = &[
    ("复制图片路径", "Ctrl+C"),
    ("移到回收站", "Delete"),
    ("显示快捷键", "F1"),
];
