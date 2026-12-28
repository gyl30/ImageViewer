use crate::{Message, frame, style};
use iced::{
    Alignment, Element, Fill, FillPortion, Point, Size, Task,
    widget::{
        button, column, container, image, mouse_area, opaque, pin, progress_bar, row, rule,
        scrollable, space, stack, text, tooltip,
    },
    window,
};
use imageviewer_core::{
    icons::{self, Cache, SIZE},
    layout::BarHeights,
    theme::Theme,
    viewer::{Action, Command, Menu, Viewer, focus_index},
};

#[derive(Clone, Copy, Debug)]
pub struct Popup {
    pub preview: bool,
    pub menu: Menu,
    pub parent: Option<Menu>,
    pub position: Point,
}

impl Popup {
    pub fn message(self, command: Command) -> Option<Message> {
        match command {
            Command::Show(menu) => Some(Message::ShowMenu(Self { menu, ..self })),
            Command::Run(action) => Some(Message::Action(action)),
            Command::Copy(path) => Some(Message::CopyPath(self.preview, path)),
            Command::Label => None,
        }
    }

    pub fn view<'a>(
        self,
        content: Element<'a, Message>,
        viewer: &Viewer,
        size: Size,
        focus: Option<&Command>,
    ) -> Element<'a, Message> {
        let items = viewer.menu(self.menu, self.preview);
        let focus = focus.and_then(|cmd| focus_index(&items, cmd));
        let kind = viewer.theme();
        let p = kind.palette();
        let height = (10.
            + items
                .iter()
                .map(|item| if item.separator_before { 37. } else { 30. })
                .sum::<f32>())
        .min(size.height - 12.);
        let width = if self.menu == Menu::Recent {
            340.
        } else {
            210.
        };
        let mut menu = column![];
        for (i, item) in items.into_iter().enumerate() {
            if item.separator_before {
                menu = menu.push(
                    container(rule::horizontal(1).style(move |theme| rule::Style {
                        color: style::color(p.border),
                        ..rule::default(theme)
                    }))
                    .padding([3, 2]),
                );
            }
            let mut line = row![
                container(text(item.label).size(14).wrapping(text::Wrapping::None))
                    .width(Fill)
                    .clip(true)
            ];
            if matches!(item.command, Command::Show(_)) {
                line = line.push(text("›").size(15));
            }
            menu = menu.push(
                button(line)
                    .width(Fill)
                    .height(30)
                    .style(style::menu_item(focus == Some(i)))
                    .on_press_maybe(self.message(item.command).filter(|_| item.enabled)),
            );
        }
        let popup = container(scrollable(menu).id("viewer-menu").style(style::scrollbar))
            .height(height)
            .width(width)
            .padding(4)
            .style(move |theme| {
                if kind.is_classic() {
                    container::Style::default()
                        .background(style::color(if kind == Theme::Xp {
                            0xffffff
                        } else {
                            0xfafafa
                        }))
                        .border(iced::border::width(1).color(style::color(p.border)))
                } else {
                    style::panel(theme)
                }
            });
        let layer = pin(opaque(popup))
            .x(self.position.x.min(size.width - width - 4.).max(4.))
            .y(self.position.y.min(size.height - height - 4.).max(4.));
        stack![
            content,
            mouse_area(space().width(Fill).height(Fill))
                .on_press(Message::Dismiss)
                .on_right_press(Message::Dismiss),
            layer
        ]
        .into()
    }
}

pub fn bars(
    viewer: &Viewer,
    id: window::Id,
    preview: bool,
    width: f32,
    maximized: bool,
    icons: &Cache<image::Handle>,
    focus: Option<&Command>,
) -> (Element<'static, Message>, Element<'static, Message>) {
    let heights = BarHeights::for_window(preview);
    let theme = viewer.theme();
    let fullscreen = preview && viewer.fullscreen();
    let mut bar = row![].align_y(Alignment::Center).spacing(1);
    if !fullscreen && theme == Theme::Mac {
        bar = bar.push(frame::controls(id, maximized, theme, icons));
    }
    let items = viewer.toolbar(preview, frame::available(width, fullscreen, theme));
    let focus = focus.and_then(|cmd| focus_index(&items, cmd));
    let label = focus
        .map(|i| items[i].label.clone())
        .unwrap_or_else(|| viewer.status(preview));
    let mut trailing = false;
    let mut x = if !fullscreen && theme == Theme::Mac {
        70.
    } else {
        8.
    };
    for (i, item) in items.into_iter().enumerate() {
        if item.command == Command::Label {
            x += item.label.len() as f32 * 8. + 8.;
            bar = bar.push(container(text(item.label).size(14)).padding([0, 6]));
            continue;
        }
        if !trailing && matches!(item.command, Command::Copy(_)) {
            bar = bar.push(space().width(Fill));
            trailing = true;
        }
        let popup = Popup {
            preview,
            menu: Menu::Background,
            parent: None,
            position: Point::new(x, heights.menu_y()),
        };
        let message = popup.message(item.command).filter(|_| item.enabled);
        let style = style::tool(theme, focus == Some(i), item.checked);
        if let Some(svg) = item.icon {
            let handle = icons.get(svg, theme, |pixels| {
                image::Handle::from_rgba(SIZE, SIZE, pixels)
            });
            let icon = image(handle).width(20).height(20).opacity(if item.enabled {
                1.
            } else {
                0.38_f32
            });
            bar = bar.push(
                tooltip(
                    button(icon).padding(7).style(style).on_press_maybe(message),
                    text(item.label).size(13),
                    tooltip::Position::Bottom,
                )
                .style(style::panel)
                .gap(5),
            );
            x += 35.;
        } else {
            x += item.label.len() as f32 * 8. + 16.;
            bar = bar.push(
                button(text(item.label).size(14))
                    .padding([7, 8])
                    .style(style)
                    .on_press_maybe(message),
            );
        }
    }
    if !trailing {
        bar = bar.push(space().width(Fill));
    }
    if !fullscreen && theme != Theme::Mac {
        bar = bar.push(frame::controls(id, maximized, theme, icons));
    }
    let bar = container(bar)
        .width(Fill)
        .height(heights.toolbar)
        .padding([0, 7])
        .align_y(Alignment::Center)
        .style(move |_| frame::title(theme));
    let mut bar = mouse_area(bar).on_right_press(Message::Context {
        preview,
        index: None,
        position: Point::new(8., heights.menu_y()),
    });
    if !fullscreen {
        bar = bar
            .on_press(Message::Drag(id))
            .on_double_click(Message::ToggleMaximize(id));
    }
    let tip = if focus.is_none() && !preview {
        viewer.status_tip(false)
    } else {
        label.clone()
    };
    let mut status = row![status_text(label, tip, Fill, width)]
        .spacing(12)
        .align_y(Alignment::Center);
    if !preview && let Some(progress) = viewer.scan_progress() {
        status = status.push(progress_bar(0.0..=1., progress).length(130).girth(6));
    }
    let detail = viewer.status_detail(preview);
    let status = status.push(status_text(
        detail.clone(),
        detail,
        iced::Shrink,
        width * 0.62,
    ));
    let footer = column![
        rule::horizontal(1).style(|theme| rule::Style {
            color: style::color(style::palette(theme).border),
            ..rule::default(theme)
        }),
        container(status)
            .width(Fill)
            .padding([0, 12])
            .height(heights.status - 1.)
            .align_y(Alignment::Center)
    ];
    let footer = container(footer).style(move |_| {
        if theme == Theme::Mac {
            container::Style::default().background(style::gradient(0xd9d9d9, 0xb6b6b6))
        } else {
            container::Style::default()
        }
    });
    (bar.into(), footer.into())
}

fn status_text(
    value: String,
    tip: String,
    width: iced::Length,
    max: f32,
) -> Element<'static, Message> {
    let label = container(text(value).size(13).wrapping(text::Wrapping::None))
        .width(width)
        .max_width(max)
        .clip(true);
    tooltip(
        label,
        text(tip).size(13).wrapping(text::Wrapping::WordOrGlyph),
        tooltip::Position::Top,
    )
    .style(style::panel)
    .gap(5)
    .into()
}

pub fn welcome(
    viewer: &Viewer,
    icons: &Cache<image::Handle>,
    preview: bool,
) -> Element<'static, Message> {
    use imageviewer_core::{icons, theme};
    let area: Element<'static, Message> = if !preview && let Some((title, label)) = viewer.welcome()
    {
        let icon = icons.get(icons::IMAGE, viewer.theme(), |data| {
            image::Handle::from_rgba(SIZE, SIZE, data)
        });
        column![
            image(icon).width(42).height(42),
            text(title).size(19),
            text(theme::FORMATS_HINT)
                .size(14)
                .color(style::color(viewer.theme().palette().muted)),
            button(text(label).size(15))
                .style(style::primary)
                .padding([8, 22])
                .on_press(Message::Action(Action::Choose))
        ]
        .align_x(Alignment::Center)
        .spacing(8)
        .into()
    } else if preview {
        text(viewer.preview_message()).size(16).into()
    } else {
        text(viewer.status(false)).size(16).into()
    };
    iced::widget::center(area).into()
}

const DIALOG_SCROLL: &str = "viewer-dialog";

fn body_height(size: Size) -> f32 {
    (size.height - 160.).max(80.)
}

pub fn reset_dialog() -> Task<Message> {
    use iced::widget::operation::{RelativeOffset, snap_to};
    snap_to(DIALOG_SCROLL, RelativeOffset::START)
}

pub fn scroll_dialog(key: &str, size: Size) -> Option<Task<Message>> {
    use iced::widget::operation::{AbsoluteOffset, scroll_by, snap_to_end};
    let y = match key {
        "home" => return Some(reset_dialog()),
        "end" => return Some(snap_to_end(DIALOG_SCROLL)),
        "up" => -24.,
        "down" => 24.,
        "pageup" => -body_height(size),
        "pagedown" => body_height(size),
        _ => return None,
    };
    Some(scroll_by(DIALOG_SCROLL, AbsoluteOffset { x: 0., y }))
}

pub fn modal<'a>(
    content: Element<'a, Message>,
    d: &imageviewer_core::viewer::Dialog,
    preview: bool,
    size: Size,
    theme: Theme,
    icons: &Cache<image::Handle>,
) -> Element<'a, Message> {
    let inner: Element<'a, Message> = if d.preview == preview {
        let buttons = row(d.buttons().iter().copied().map(|(alt, label)| {
            button(text(label).size(14))
                .padding([7, 12])
                .style(style::control(d.alternate == alt))
                .on_press(Message::Action(Action::Respond(alt)))
                .into()
        }))
        .spacing(8);
        let p = theme.palette();
        let close = frame::control(
            theme,
            icons,
            "关闭",
            icons::CLOSE,
            Message::Action(Action::Respond(false)),
        );
        let title = text(d.title()).size(15).width(Fill);
        let title = if theme == Theme::Mac {
            row![close, title.center(), space().width(20)]
        } else {
            row![title, close]
        };
        let title = container(title.align_y(Alignment::Center))
            .padding([3, 8])
            .style(move |_| frame::title(theme));
        let row = |scope: &'static str, action: &'static str, keys: &'static str, c| {
            row![
                text(scope).size(14).width(42).color(style::color(c)),
                text(action)
                    .size(14)
                    .width(FillPortion(45))
                    .wrapping(text::Wrapping::WordOrGlyph),
                text(keys)
                    .size(14)
                    .width(FillPortion(55))
                    .wrapping(text::Wrapping::WordOrGlyph)
            ]
            .spacing(8)
            .padding([5, 6])
        };
        let mut contents = column![].spacing(6).padding([8, 12]);
        let body: Element<'_, Message> = if let Some(picker) = d.picker() {
            let nav = iced::widget::row(picker.navigation().into_iter().map(|item| {
                button(text(item.label).size(14))
                    .style(style::control(item.selected))
                    .on_press(Message::Action(Action::Pick(item.action)))
                    .into()
            }))
            .spacing(4);
            contents = contents
                .push(
                    container(
                        text(picker.heading())
                            .size(14)
                            .wrapping(text::Wrapping::None),
                    )
                    .width(Fill)
                    .clip(true),
                )
                .push(nav);
            column(picker.rows().map(|item| {
                button(
                    container(text(item.label).size(14).wrapping(text::Wrapping::None))
                        .width(Fill)
                        .clip(true),
                )
                .width(Fill)
                .height(28)
                .style(style::menu_item(item.selected))
                .on_press(Message::Action(Action::Pick(item.action)))
                .into()
            }))
            .height(280)
            .into()
        } else if let Some(rows) = d.rows() {
            contents = contents
                .push(row("范围", "操作", "快捷键", p.muted))
                .push(rule::horizontal(1));
            let mut previous = "";
            column(rows.enumerate().map(|(i, (scope, action, keys))| {
                let header = if scope == previous { "" } else { scope };
                previous = scope;
                container(row(header, action, keys, p.accent))
                    .style(move |_| {
                        let bg = if theme == Theme::Mac && i % 2 == 1 {
                            0xedf3fc
                        } else if theme.is_classic() {
                            0xffffff
                        } else {
                            p.surface
                        };
                        container::Style::default().background(style::color(bg))
                    })
                    .into()
            }))
            .into()
        } else if let Some(value) = d.interval_input() {
            column![
                text("每张图片显示的秒数（0.1 至 60）").size(14),
                container(text(format!("{value}│")).size(15))
                    .padding(8)
                    .width(Fill)
                    .style(move |_| container::Style::default()
                        .border(iced::border::width(1).color(style::color(p.accent)))
                        .background(style::color(p.raised)))
            ]
            .spacing(8)
            .into()
        } else {
            text(d.body())
                .size(14)
                .width(Fill)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        };
        contents = contents
            .push(
                container(
                    scrollable(body)
                        .id(DIALOG_SCROLL)
                        .style(style::scrollbar)
                        .spacing(6),
                )
                .max_height(if d.picker().is_some() {
                    (size.height - 190.).max(50.)
                } else {
                    body_height(size)
                }),
            )
            .push(container(buttons).align_right(Fill));
        container(column![title, contents])
            .width(600f32.min(size.width - 24.))
            .style(move |_| {
                container::Style::default()
                    .background(style::color(p.surface))
                    .border(
                        iced::border::width(1).color(style::color(if theme == Theme::Xp {
                            0x0a50ce
                        } else {
                            p.border
                        })),
                    )
            })
            .into()
    } else {
        space().into()
    };
    let scrim = iced::widget::center(inner)
        .style(|_| container::Style::default().background(iced::Color::BLACK.scale_alpha(0.4)));
    stack![content, opaque(scrim)].into()
}
