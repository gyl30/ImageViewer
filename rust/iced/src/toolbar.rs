use crate::{Message, style};
use iced::{
    Alignment, Element, Fill, FillPortion, Point, Size, Task,
    widget::{
        button, column, container, image, mouse_area, opaque, pin, progress_bar, row, rule,
        scrollable, space, stack, text, tooltip,
    },
    window,
};
use imageviewer_core::{
    icons::{Cache, SIZE},
    layout::BarHeights,
    viewer::{Action, Command, Menu, Viewer, focus_index},
};

#[derive(Clone, Copy, Debug)]
pub struct Popup {
    pub preview: bool,
    pub menu: Menu,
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
        let items = viewer.menu(self.menu, self.preview, size.width);
        let focus = focus.and_then(|cmd| focus_index(&items, cmd));
        let height = (8. + items.len() as f32 * 32.).min(size.height - 12.);
        let width = if matches!(self.menu, Menu::Recent | Menu::RecentGroup(_)) {
            340.
        } else {
            224.
        };
        let menu = column(items.into_iter().enumerate().map(|(i, item)| {
            let label = match item.command {
                Command::Show(_) => format!("{}   ›", item.label),
                _ => item.label,
            };
            button(container(text(label).size(14).wrapping(text::Wrapping::None)).clip(true))
                .width(Fill)
                .height(32)
                .style(style::control(focus == Some(i)))
                .on_press_maybe(self.message(item.command).filter(|_| item.enabled))
                .into()
        }));
        let popup = container(scrollable(menu).id("viewer-menu"))
            .height(height)
            .width(width)
            .padding(4)
            .style(style::panel);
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
    icons: &Cache<image::Handle>,
    focus: Option<&Command>,
) -> (Element<'static, Message>, Element<'static, Message>) {
    let heights = BarHeights::for_window(preview);
    let mut bar = row![].align_y(Alignment::Center).spacing(3);
    let items = viewer.toolbar(preview, width);
    let focus = focus.and_then(|cmd| focus_index(&items, cmd));
    let label = focus
        .map(|i| items[i].label.clone())
        .unwrap_or_else(|| viewer.status(preview));
    for (i, item) in items.into_iter().enumerate() {
        if item.command == Command::Label {
            bar = bar.push(text(item.label).size(14));
            continue;
        }
        if item.command == Command::Run(Action::Help(false))
            || (preview && item.command == Command::Show(Menu::More))
        {
            let spacer = mouse_area(space().width(Fill).height(heights.toolbar));
            bar = bar.push(if preview && viewer.fullscreen() {
                spacer
            } else {
                spacer
                    .on_press(Message::Drag(id))
                    .on_double_click(Message::ToggleMaximize(id))
            });
        }
        let x = match item.command {
            Command::Show(Menu::More) => width,
            Command::Show(Menu::Recent) => 112.,
            Command::Show(Menu::Sort) => 175.,
            _ => 135.,
        };
        let popup = Popup {
            preview,
            menu: Menu::More,
            position: Point::new(x, heights.menu_y()),
        };
        let message = popup.message(item.command).filter(|_| item.enabled);
        if let Some(svg) = item.icon {
            let handle = icons.get(svg, viewer.dark(), |pixels| {
                image::Handle::from_rgba(SIZE, SIZE, pixels)
            });
            let icon = image(handle).width(20).height(20).opacity(if item.enabled {
                1.
            } else {
                0.38_f32
            });
            bar = bar.push(
                tooltip(
                    button(icon)
                        .padding(7)
                        .style(style::control(focus == Some(i)))
                        .on_press_maybe(message),
                    text(item.label).size(13),
                    tooltip::Position::Bottom,
                )
                .style(style::panel)
                .gap(5),
            );
        } else {
            bar = bar.push(
                button(text(item.label).size(14))
                    .padding([7, 10])
                    .style(style::control(focus == Some(i)))
                    .on_press_maybe(message),
            );
        }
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
        let icon = icons.get(icons::IMAGE, viewer.dark(), |data| {
            image::Handle::from_rgba(SIZE, SIZE, data)
        });
        column![
            image(icon).width(42).height(42),
            text(title).size(19),
            text(theme::FORMATS_HINT)
                .size(14)
                .color(style::color(theme::Palette::new(viewer.dark()).muted)),
            button(text(label).size(15))
                .style(style::primary)
                .padding([8, 22])
                .on_press(Message::Action(Action::Folder))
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
    (size.height - 130.).max(80.)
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
        let body: Element<'_, Message> = if let Some(rows) = d.rows() {
            column(rows.map(|(action, keys)| {
                row![
                    text(action).size(14).width(FillPortion(2)),
                    text(keys)
                        .size(14)
                        .width(FillPortion(3))
                        .wrapping(text::Wrapping::WordOrGlyph)
                ]
                .spacing(12)
                .into()
            }))
            .spacing(8)
            .into()
        } else {
            text(d.body())
                .size(14)
                .width(Fill)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        };
        container(
            column![
                text(d.title()).size(17),
                container(scrollable(body).id(DIALOG_SCROLL).spacing(6))
                    .max_height(body_height(size)),
                container(buttons).align_right(Fill)
            ]
            .spacing(10),
        )
        .width(600f32.min(size.width - 24.))
        .padding(16)
        .style(style::panel)
        .into()
    } else {
        space().into()
    };
    let scrim = iced::widget::center(inner)
        .style(|_| container::Style::default().background(iced::Color::BLACK.scale_alpha(0.4)));
    stack![content, opaque(scrim)].into()
}
