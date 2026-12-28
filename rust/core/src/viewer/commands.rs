//! 共享操作及其可用状态。窗口负责菜单的定位、焦点和剪贴板。
use super::{Action, Viewer};
use crate::{catalog::SortKey, icons, platform::RecentGroup, view::Mode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Recent,
    RecentGroups,
    RecentGroup(RecentGroup),
    Sort,
    Display,
    Interval,
    More,
    GallerySelection,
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
}

impl Tool {
    fn new(label: impl Into<String>, command: Command) -> Self {
        let enabled = command != Command::Label;
        Self {
            label: label.into(),
            command,
            icon: None,
            enabled,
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

    fn checked(mut self, checked: bool) -> Self {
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

fn file_actions(path: Option<&std::path::PathBuf>) -> [Tool; 3] {
    let file = |label, action: fn(_) -> Action| {
        Tool::new(
            label,
            path.map_or(Command::Label, |p| Command::Run(action(p.clone()))),
        )
    };
    [
        Tool::new("复制图片路径  Ctrl+C", Command::Copy(path.cloned())).enabled(path.is_some()),
        file("在文件管理器中显示", Action::RevealPath),
        file("移到回收站  Delete", Action::TrashPath),
    ]
}

const WIDE: f32 = 540.;

impl Viewer {
    pub fn toolbar(&self, preview: bool, width: f32) -> Vec<Tool> {
        use Action::*;
        let more = show("更多", Menu::More).icon(icons::MORE);
        if !preview {
            let (icon, label) = crate::theme::toggle(self.dark());
            return vec![
                run("打开", Folder),
                show("最近", Menu::Recent),
                run("快捷键  F1", Help(false)).icon(icons::HELP),
                run(label, Theme).icon(icon),
                more,
            ];
        }
        let Some(p) = &self.preview else {
            return vec![];
        };
        let count = p.source.count(&self.catalog);
        let mode = match self.settings.preview.mode {
            Mode::Fit => icons::FIT,
            Mode::Actual => icons::ACTUAL_SIZE,
            Mode::Width => icons::FIT_WIDTH,
        };
        let mut items = vec![
            run("返回图库  Esc", Close).icon(icons::GRID),
            run("上一张  ←", Previous)
                .icon(icons::PREVIOUS)
                .enabled(p.index > 0),
            Tool::new(format!("{} / {count}", p.index + 1), Command::Label),
            run("下一张  →", Next)
                .icon(icons::NEXT)
                .enabled(p.index + 1 < count),
            show("显示方式", Menu::Display).icon(mode),
            run("缩小  −", Zoom(1. / 1.2)).icon(icons::ZOOM_OUT),
            run("放大  +", Zoom(1.2)).icon(icons::ZOOM_IN),
        ];
        if width >= WIDE {
            items.push(run("右转  Ctrl+R", RotateRight).icon(icons::ROTATE_RIGHT));
        }
        if width >= WIDE || p.playing {
            items.push(if p.playing {
                run("暂停幻灯片  F5", Slideshow).icon(icons::PAUSE)
            } else {
                run("播放幻灯片  F5", Slideshow).icon(icons::PLAY)
            });
        }
        items.push(more);
        items
    }

    pub fn open_menu(&mut self, menu: Menu, preview: bool) -> Menu {
        if !preview && menu == Menu::More {
            self.menu_target = self.selection;
            Menu::GallerySelection
        } else {
            menu
        }
    }

    pub fn menu(&self, menu: Menu, preview: bool, width: f32) -> Vec<Tool> {
        use Action::*;
        let settings = &self.settings.preview;
        let context = menu == Menu::Context;
        match menu {
            Menu::RecentGroups => {
                return self
                    .settings
                    .recent_groups()
                    .map(|(label, group)| show(label, Menu::RecentGroup(group)))
                    .collect();
            }
            Menu::Recent | Menu::RecentGroup(_) => {
                let group = match menu {
                    Menu::RecentGroup(group) => Some(group),
                    _ => None,
                };
                let mut items: Vec<_> = self
                    .settings
                    .available_recent(group)
                    .enumerate()
                    .map(|(i, path)| {
                        run(
                            format!(
                                "{}   {}",
                                i + 1,
                                if group.is_some() {
                                    path.to_string_lossy()
                                } else {
                                    super::name(path)
                                }
                            ),
                            Open(path.clone()),
                        )
                    })
                    .collect();
                if items.is_empty() {
                    items.push(Tool::new("暂无最近记录", Command::Label));
                }
                return items;
            }
            Menu::Sort => {
                let sort = self.settings.sort;
                return vec![
                    run("文件名", Sort(SortKey::Name)).checked(sort.key == SortKey::Name),
                    run("修改时间", Sort(SortKey::Modified)).checked(sort.key == SortKey::Modified),
                    run("文件大小", Sort(SortKey::Size)).checked(sort.key == SortKey::Size),
                    run("倒序", Reverse).checked(sort.descending),
                ];
            }
            Menu::Display => {
                return vec![
                    run("适应窗口  Ctrl+0", Fit).checked(settings.mode == Mode::Fit),
                    run("原始大小  Ctrl+1", Original).checked(settings.mode == Mode::Actual),
                    run("适应宽度  Ctrl+2", FitWidth).checked(settings.mode == Mode::Width),
                ];
            }
            Menu::Interval => {
                return (1..=60)
                    .map(|s| {
                        run(format!("{s} 秒"), Interval(s))
                            .checked(f64::from(s) == settings.seconds)
                    })
                    .collect();
            }
            Menu::More | Menu::GallerySelection => {}
            Menu::Context if preview => {}
            Menu::Context | Menu::Background => {
                let mut items = Vec::new();
                if context && let Some(i) = self.menu_target {
                    let path = &self.catalog.photos()[i].path;
                    items.push(run("打开  Enter", PreviewPath(path.clone())));
                    items.extend(file_actions(Some(path)));
                }
                items.push(show("排序", Menu::Sort));
                if self.settings.available_recent(None).next().is_some() {
                    items.push(show("最近打开", Menu::RecentGroups));
                }
                items.push(run("清理缩略图缓存", ClearCache));
                items.push(run("打开新文件夹", Folder));
                return items;
            }
        }
        let mut items = Vec::new();
        if preview {
            let playing = self.preview.as_ref().is_some_and(|p| p.playing);
            if context {
                items.push(show("显示方式", Menu::Display));
            }
            items.push(run("左转  Ctrl+L", RotateLeft));
            if context || width < WIDE {
                items.push(run("右转  Ctrl+R", RotateRight));
            }
            items.extend([
                run("水平翻转  Ctrl+H", FlipH),
                run("垂直翻转  Ctrl+Shift+H", FlipV),
            ]);
            if context || (width < WIDE && !playing) {
                items.push(run(
                    if playing {
                        "暂停幻灯片  F5"
                    } else {
                        "播放幻灯片  F5"
                    },
                    Slideshow,
                ));
            }
            items.extend([
                show(
                    format!("播放间隔 · {} 秒", settings.seconds),
                    Menu::Interval,
                ),
                run("循环播放", Loop).checked(settings.looping),
            ]);
            items.extend([
                Tool::new("复制图片路径  Ctrl+C", Command::Copy(None)),
                run("在文件管理器中显示", Reveal),
                run(
                    if self.fullscreen() {
                        "退出全屏  F11"
                    } else {
                        "全屏  F11"
                    },
                    Fullscreen,
                ),
                run(crate::theme::toggle(self.dark()).1, Theme),
                run("快捷键  F1", Help(true)),
                run("移到回收站  Delete", Trash),
            ]);
        } else {
            items.extend([
                run("打开图片  Ctrl+Shift+O", File),
                show("排序", Menu::Sort),
                run("清理缩略图缓存", ClearCache),
            ]);
            let target = if menu == Menu::GallerySelection {
                self.menu_target
            } else {
                self.selection
            };
            let path = target
                .and_then(|i| self.catalog.photos().get(i))
                .map(|photo| &photo.path);
            items.extend(file_actions(path));
        }
        items
    }
}

impl Menu {
    pub fn shortcut(key: &str, ctrl: bool, shift: bool, alt: bool, preview: bool) -> Option<Self> {
        (ctrl && !shift && alt && !preview && key.eq_ignore_ascii_case("o")).then_some(Self::Recent)
    }

    pub fn numbered(self, key: &str, items: &[Tool]) -> Option<Command> {
        if !matches!(self, Self::Recent | Self::RecentGroup(_)) {
            return None;
        }
        let i = key.parse::<usize>().ok()?.checked_sub(1)?;
        items
            .get(i)
            .filter(|t| t.enabled)
            .map(|t| t.command.clone())
    }
}

/// 工具栏重排后按命令定位焦点。收起的操作由“更多”接收焦点。
pub fn focus_index(items: &[Tool], command: &Command) -> Option<usize> {
    let find = |target: &Command| {
        items
            .iter()
            .position(|item| item.enabled && item.command == *target)
    };
    find(command).or_else(|| match command {
        Command::Run(Action::RotateRight | Action::Slideshow) => find(&Command::Show(Menu::More)),
        _ => None,
    })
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
    let reverse = match key {
        "escape" => return Dismiss,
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
