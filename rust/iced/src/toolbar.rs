use crate::{Message, frame, style};
use iced::{
    Alignment, Element, Fill, Point, Size, Task,
    widget::{
        button, canvas, column, container, image, mouse_area, opaque, pin, progress_bar, row, rule,
        scrollable, space, stack, text, tooltip,
    },
    window,
};
use imageviewer_core::{
    icons::{self, Cache, SIZE},
    layout::BarHeights,
    theme::Theme,
    viewer::{Action, Command, Menu, Viewer, focus_index, shortcuts},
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
    let items = viewer.toolbar(preview, theme.toolbar_width(width, !fullscreen));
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
    let area: Element<'static, Message> = if !preview && let Some(title) = viewer.welcome() {
        let icon = icons.get(icons::IMAGE, viewer.theme(), |data| {
            image::Handle::from_rgba(SIZE, SIZE, data)
        });
        column![
            image(icon).width(42).height(42),
            text(title).size(19),
            text(theme::OPEN_HINT)
                .size(14)
                .color(style::color(viewer.theme().palette().muted)),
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

struct ResizeSheet(shortcuts::Bounds, Size);

impl canvas::Program<Message> for ResizeSheet {
    type State = Option<(Point, shortcuts::Edge, shortcuts::Bounds)>;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::mouse::{Button, Event as Mouse};
        match event {
            iced::Event::Mouse(Mouse::ButtonPressed(Button::Left)) if cursor.is_over(bounds) => {
                let p = cursor.position_in(bounds)?;
                *state = Some((cursor.position()?, self.0.hit(p.x, p.y)?, self.0));
                Some(canvas::Action::capture())
            }
            iced::Event::Mouse(Mouse::CursorMoved { position }) => {
                let (start, edge, sheet) = (*state)?;
                let delta = *position - start;
                let panel = sheet.resize(edge, [delta.x, delta.y], [self.1.width, self.1.height]);
                Some(canvas::Action::publish(Message::SheetSize(panel)).and_capture())
            }
            iced::Event::Mouse(Mouse::ButtonReleased(Button::Left))
            | iced::Event::Window(window::Event::Unfocused) => {
                *state = None;
                None
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        use iced::mouse::Interaction::*;
        let edge = state.map(|(_, edge, _)| edge).or_else(|| {
            cursor
                .position_in(bounds)
                .and_then(|p| self.0.hit(p.x, p.y))
        });
        match edge {
            Some([0, _]) => ResizingVertically,
            Some([_, 0]) => ResizingHorizontally,
            Some([x, y]) if x == y => ResizingDiagonallyDown,
            Some(_) => ResizingDiagonallyUp,
            Option::None => iced::mouse::Interaction::default(),
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        _: &iced::Renderer,
        _: &iced::Theme,
        _: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        Vec::new()
    }
}

fn body_height(size: Size, panel: Option<shortcuts::Panel>) -> f32 {
    match panel {
        Some(p) => (p.bounds([size.width, size.height]).height - 100.).max(1.),
        None => (size.height - 160.).max(80.),
    }
}

pub fn reset_dialog() -> Task<Message> {
    use iced::widget::operation::{RelativeOffset, snap_to};
    snap_to(DIALOG_SCROLL, RelativeOffset::START)
}

pub fn scroll_dialog(
    key: &str,
    size: Size,
    panel: Option<shortcuts::Panel>,
) -> Option<Task<Message>> {
    use iced::widget::operation::{AbsoluteOffset, scroll_by, snap_to_end};
    let y = match key {
        "home" => return Some(reset_dialog()),
        "end" => return Some(snap_to_end(DIALOG_SCROLL)),
        "up" => -24.,
        "down" => 24.,
        "pageup" => -body_height(size, panel),
        "pagedown" => body_height(size, panel),
        _ => return None,
    };
    Some(scroll_by(DIALOG_SCROLL, AbsoluteOffset { x: 0., y }))
}

pub fn modal<'a>(
    content: Element<'a, Message>,
    d: &imageviewer_core::viewer::Dialog,
    sheet: shortcuts::Panel,
    preview: bool,
    size: Size,
    theme: Theme,
    icons: &Cache<image::Handle>,
) -> Element<'a, Message> {
    let inner: Element<'a, Message> = if d.preview == preview {
        let panel = d.rows().map(|_| sheet);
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
            let mut list = column![];
            for (i, (first, (scope, action, keys))) in shortcuts::grouped(rows).enumerate() {
                if first {
                    list = list.push(
                        container(text(scope).size(14).font(iced::Font {
                            weight: iced::font::Weight::Bold,
                            ..iced::Font::default()
                        }))
                        .padding([6, 10])
                        .width(Fill)
                        .style(move |_| {
                            container::Style::default().background(style::color(p.raised))
                        }),
                    );
                }
                let mut line = row![
                    text(action)
                        .size(14)
                        .width(Fill)
                        .wrapping(text::Wrapping::WordOrGlyph)
                ]
                .align_y(Alignment::Center)
                .spacing(5);
                for k in shortcuts::keycaps(keys) {
                    let key = text(k).size(13);
                    line = if scope == "鼠标操作" {
                        line.push(key)
                    } else {
                        line.push(container(key).padding([3, 7]).style(move |_| {
                            container::Style::default()
                                .background(style::color(p.raised))
                                .border(
                                    iced::border::width(1)
                                        .rounded(4)
                                        .color(style::color(p.border)),
                                )
                        }))
                    };
                }
                let bg = if theme == Theme::Mac && i % 2 == 1 {
                    0xedf3fc
                } else if theme.is_classic() {
                    0xffffff
                } else {
                    p.surface
                };
                list = list.push(
                    container(line)
                        .padding([4, 10])
                        .style(move |_| container::Style::default().background(style::color(bg))),
                );
            }
            list.into()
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
                    body_height(size, panel)
                }),
            )
            .push(container(buttons).align_right(Fill));
        container(column![title, contents])
            .width(panel.map_or(600f32.min(size.width - 24.), |p| {
                p.bounds([size.width, size.height]).width
            }))
            .height(panel.map_or(iced::Length::Shrink, |p| {
                iced::Length::Fixed(p.bounds([size.width, size.height]).height)
            }))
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
    let scrim = if d.preview == preview && d.rows().is_some() {
        let b = sheet.bounds([size.width, size.height]);
        let edges = canvas(ResizeSheet(b, size)).width(Fill).height(Fill);
        container(
            stack![pin(inner).x(b.x).y(b.y), edges]
                .width(Fill)
                .height(Fill),
        )
    } else {
        iced::widget::center(inner)
    }
    .style(|_| container::Style::default().background(iced::Color::BLACK.scale_alpha(0.4)));
    stack![content, opaque(scrim)].into()
}
