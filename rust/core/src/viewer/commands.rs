//! 共享操作及其可用状态。窗口负责菜单的定位、焦点和剪贴板。
use super::{Action, Viewer};
use crate::{catalog::SortKey, icons, platform::Settings, theme::Theme, view::Mode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Recent,
    Themes,
    Orientation,
    Sort,
    Display,
    Interval,
    Context,
    Background,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Run(Action),
    Show(Menu),
    Copy(Option<std::path::PathBuf>),
    Label,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub label: String,
    pub command: Command,
    pub icon: Option<&'static [u8]>,
    pub enabled: bool,
    pub checked: bool,
    pub separator_before: bool,
}

impl Tool {
    fn new(label: impl Into<String>, command: Command) -> Self {
        let enabled = command != Command::Label;
        Self {
            label: label.into(),
            command,
            icon: None,
            enabled,
            checked: false,
            separator_before: false,
        }
    }

    fn icon(mut self, svg: &'static [u8]) -> Self {
        self.icon = Some(svg);
        self
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn group(mut self) -> Self {
        self.separator_before = true;
        self
    }

    fn active(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        if checked {
            self.label.insert_str(0, "✓  ");
        }
        self
    }
}

fn run(label: impl Into<String>, action: Action) -> Tool {
    Tool::new(label, Command::Run(action))
}
fn show(label: impl Into<String>, menu: Menu) -> Tool {
    Tool::new(label, Command::Show(menu))
}

#[derive(Clone, Copy)]
pub struct PreviewControls {
    pub index: usize,
    pub count: usize,
    pub playing: bool,
    pub fullscreen: bool,
}

/// 工具栏读取当前选择，右键菜单读取打开时的图片，翻页不会改变菜单目标。
pub struct Controls<'a> {
    pub settings: &'a Settings,
    pub preview: Option<PreviewControls>,
    pub selected: Option<&'a std::path::Path>,
}

impl Viewer {
    fn controls(&self, selection: Option<usize>) -> Controls<'_> {
        Controls {
            settings: &self.settings,
            preview: self.preview.as_ref().map(|p| PreviewControls {
                index: p.index,
                count: p.source.count(&self.catalog),
                playing: p.playing,
                fullscreen: self.fullscreen(),
            }),
            selected: selection
                .and_then(|i| self.catalog.photos().get(i))
                .map(|p| p.path.as_path()),
        }
    }

    pub fn toolbar(&self, preview: bool, width: f32) -> Vec<Tool> {
        self.controls(self.selection).toolbar(preview, width)
    }

    pub fn menu(&self, menu: Menu, preview: bool) -> Vec<Tool> {
        self.controls(self.menu_target).menu(menu, preview)
    }
}

impl Controls<'_> {
    pub fn toolbar(&self, preview: bool, width: f32) -> Vec<Tool> {
        use Action::*;
        if !preview {
            let mut items = vec![
                run("打开图片或文件夹", Choose).icon(icons::OPEN),
                Tool::new("ImageViewer", Command::Label),
            ];
            if let Some(path) = self.selected {
                items.push(
                    Tool::new("复制图片路径", Command::Copy(Some(path.into())))
                        .icon(icons::COPY_PATH),
                );
                items.push(run("在文件管理器中显示", RevealPath(path.into())).icon(icons::FOLDER));
            }
            return items;
        }
        let Some(p) = self.preview else {
            return vec![];
        };
        let mut items = vec![
            run("返回图库  Esc", Close).icon(icons::GRID),
            run("上一张  ←", Previous)
                .icon(icons::PREVIOUS)
                .enabled(p.index > 0),
            Tool::new(format!("{} / {}", p.index + 1, p.count), Command::Label),
            run("下一张  →", Next)
                .icon(icons::NEXT)
                .enabled(p.index + 1 < p.count),
        ];
        // 与 Qt 保持相同的收起优先级。先预留导航、页码和播放键，再按组分配宽度。
        let digits = (p.index + 1).ilog10() + p.count.max(1).ilog10() + 2;
        let mut space = width - 4. * 40. - 42. - digits as f32 * 9.;
        let mut reserve = |cost: f32| {
            if space < cost {
                return false;
            }
            space -= cost;
            true
        };
        let zoom = reserve(80.);
        let fullscreen = reserve(40.);
        let modes = reserve(128.);
        let rotation = reserve(80.);
        let interval = reserve(92.);
        let files = reserve(80.);
        if zoom {
            items.extend([
                run("缩小  −", Zoom(1. / 1.2)).icon(icons::ZOOM_OUT),
                run("放大  +", Zoom(1.2)).icon(icons::ZOOM_IN),
            ]);
        }
        if modes {
            let mode = self.settings.preview.mode;
            items.extend([
                run("适应窗口  Ctrl+0", Fit)
                    .icon(icons::FIT)
                    .active(mode == Mode::Fit),
                run("1:1", Original).active(mode == Mode::Actual),
                run("适应宽度  Ctrl+2", FitWidth)
                    .icon(icons::FIT_WIDTH)
                    .active(mode == Mode::Width),
            ]);
        }
        if rotation {
            items.extend([
                run("左转  Ctrl+L", RotateLeft).icon(icons::ROTATE_LEFT),
                run("右转  Ctrl+R", RotateRight).icon(icons::ROTATE_RIGHT),
            ]);
        }
        items.push(if p.playing {
            run("暂停幻灯片  F5", Slideshow)
                .icon(icons::PAUSE)
                .active(true)
        } else {
            run("播放幻灯片  F5", Slideshow).icon(icons::PLAY)
        });
        if interval {
            items.push(show(
                format!("{} 秒", self.settings.preview.seconds),
                Menu::Interval,
            ));
        }
        if fullscreen {
            items.push(if p.fullscreen {
                run("退出全屏  F11", Fullscreen)
                    .icon(icons::EXIT_FULLSCREEN)
                    .active(true)
            } else {
                run("全屏  F11", Fullscreen).icon(icons::FULLSCREEN)
            });
        }
        if files {
            items.push(
                Tool::new("复制图片路径  Ctrl+C", Command::Copy(None)).icon(icons::COPY_PATH),
            );
            items.push(run("在文件管理器中显示", Reveal).icon(icons::FOLDER));
        }
        items
    }

    pub fn menu(&self, menu: Menu, preview: bool) -> Vec<Tool> {
        use Action::*;
        let settings = &self.settings.preview;
        let sort = self.settings.sort;
        match menu {
            Menu::Recent => {
                let mut items: Vec<_> = self
                    .settings
                    .available_recent()
                    .enumerate()
                    .map(|(i, path)| {
                        let name = super::name(path);
                        let label = if i < 9 {
                            format!("{}  {name}", i + 1)
                        } else {
                            name.into()
                        };
                        run(label, Open(path.clone()))
                    })
                    .collect();
                if items.is_empty() {
                    items.push(Tool::new("暂无最近记录", Command::Label));
                }
                items
            }
            Menu::Themes => Theme::ALL
                .into_iter()
                .map(|theme| {
                    run(theme.label(), SetTheme(theme)).checked(theme == self.settings.theme())
                })
                .collect(),
            Menu::Sort => vec![
                run("文件名", Sort(SortKey::Name)).checked(sort.key == SortKey::Name),
                run("修改时间", Sort(SortKey::Modified)).checked(sort.key == SortKey::Modified),
                run("文件大小", Sort(SortKey::Size)).checked(sort.key == SortKey::Size),
                run("倒序", Reverse).checked(sort.descending).group(),
            ],
            Menu::Display => vec![
                run("缩小", Zoom(1. / 1.2)),
                run("放大", Zoom(1.2)),
                run("适应窗口", Fit)
                    .checked(settings.mode == Mode::Fit)
                    .group(),
                run("1:1", Original).checked(settings.mode == Mode::Actual),
                run("适应宽度", FitWidth).checked(settings.mode == Mode::Width),
            ],
            Menu::Orientation => vec![
                run("左转", RotateLeft),
                run("右转", RotateRight),
                run("水平翻转", FlipH).group(),
                run("垂直翻转", FlipV),
            ],
            Menu::Interval => [1, 2, 3, 5, 10, 15, 30, 60]
                .into_iter()
                .map(|s| {
                    run(format!("{s} 秒"), Interval(s)).checked(f64::from(s) == settings.seconds)
                })
                .chain([
                    run("自定义…", CustomInterval),
                    run("循环播放", Loop).checked(settings.looping).group(),
                ])
                .collect(),
            Menu::Context | Menu::Background if preview => vec![
                run("全屏", Fullscreen).checked(self.preview.is_some_and(|p| p.fullscreen)),
                show("缩放", Menu::Display),
                show("旋转与翻转", Menu::Orientation),
                run("幻灯片", Slideshow)
                    .checked(self.preview.is_some_and(|p| p.playing))
                    .group(),
                show("播放设置", Menu::Interval),
                Tool::new("复制路径", Command::Copy(None)).group(),
                run("定位文件", Reveal),
                show("主题", Menu::Themes).group(),
                run("快捷键", Help(true)),
                run("移到回收站", Trash).group(),
            ],
            Menu::Context if let Some(path) = self.selected => vec![
                run("预览", PreviewPath(path.into())),
                Tool::new("复制路径", Command::Copy(Some(path.into()))),
                run("定位文件", RevealPath(path.into())),
                run("移到回收站", TrashPath(path.into())).group(),
            ],
            Menu::Context | Menu::Background => vec![
                run("打开…", Choose),
                show("最近打开", Menu::Recent),
                show("排序", Menu::Sort).group(),
                show("主题", Menu::Themes),
                run("快捷键", Help(false)).group(),
                run("清理缩略图缓存", ClearCache),
            ],
        }
    }
}

impl Menu {
    pub fn window(preview: bool) -> Self {
        if preview {
            Self::Context
        } else {
            Self::Background
        }
    }

    pub fn shortcut(key: &str, ctrl: bool, shift: bool, alt: bool, preview: bool) -> Option<Self> {
        if !ctrl
            && !alt
            && ((shift && key.eq_ignore_ascii_case("f10")) || key.eq_ignore_ascii_case("menu"))
        {
            return Some(Self::window(preview));
        }
        (ctrl && !shift && alt && !preview && key.eq_ignore_ascii_case("o")).then_some(Self::Recent)
    }

    pub fn numbered(self, key: &str, items: &[Tool]) -> Option<Command> {
        if self != Self::Recent || key.len() != 1 {
            return None;
        }
        let i = key.parse::<usize>().ok()?.checked_sub(1)?;
        items
            .get(i)
            .filter(|t| t.enabled)
            .map(|t| t.command.clone())
    }
}

pub fn focus_index(items: &[Tool], command: &Command) -> Option<usize> {
    items
        .iter()
        .position(|item| item.enabled && item.command == *command)
}

/// 自绘控件的键盘导航。越过工具栏两端时将焦点归还画布。
#[derive(Debug, PartialEq)]
pub enum Navigation {
    Focus(Option<usize>),
    Activate(Command),
    Dismiss,
    Pass,
}

pub fn navigate_focused(
    items: &[Tool],
    menu: Option<Menu>,
    focus: Option<&Command>,
    key: &str,
    shift: bool,
) -> Navigation {
    let index = focus.and_then(|cmd| focus_index(items, cmd));
    if focus.is_some() && index.is_none() {
        return Navigation::Dismiss;
    }
    navigate_controls(items, menu, index, key, shift)
}

pub fn navigate_controls(
    items: &[Tool],
    menu: Option<Menu>,
    focus: Option<usize>,
    key: &str,
    shift: bool,
) -> Navigation {
    use Navigation::*;
    if let Some(cmd) = menu.and_then(|m| m.numbered(key, items)) {
        return Activate(cmd);
    }
    if menu.is_none() && focus.is_none() && key != "tab" {
        return Pass;
    }
    let mut enabled = items
        .iter()
        .enumerate()
        .filter(|(_, t)| t.enabled)
        .map(|(i, _)| i);
    let current = focus.filter(|&i| items.get(i).is_some_and(|t| t.enabled));
    if menu.is_some()
        && matches!(key, "right" | "arrowright")
        && let Some(i) = current
        && let Command::Show(submenu) = items[i].command
    {
        return Activate(Command::Show(submenu));
    }
    let reverse = match key {
        "escape" => return Dismiss,
        "home" if menu.is_some() => return Focus(enabled.next()),
        "end" if menu.is_some() => return Focus(enabled.next_back()),
        "space" | "enter" | "return" => {
            let target = if focus.is_none() {
                enabled.next()
            } else {
                current
            };
            return target.map_or(Dismiss, |i| Activate(items[i].command.clone()));
        }
        "tab" => shift,
        "up" | "arrowup" | "left" | "arrowleft" => true,
        "down" | "arrowdown" | "right" | "arrowright" => false,
        _ if menu.is_some() => return Focus(current),
        _ => return Pass,
    };
    let next = if reverse {
        enabled.clone().rfind(|&i| current.is_none_or(|c| i < c))
    } else {
        enabled.clone().find(|&i| current.is_none_or(|c| i > c))
    };
    if menu.is_some() && next.is_none() {
        Focus(if reverse {
            enabled.next_back()
        } else {
            enabled.next()
        })
    } else {
        Focus(next)
    }
}
