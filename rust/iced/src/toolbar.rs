use crate::Message;
use iced::{
    Alignment, Element, Fill, Point, Size,
    widget::{
        button, column, container, image, mouse_area, opaque, pin, row, scrollable, space, stack,
        text, tooltip,
    },
};
use imageviewer_core::{
    icons::{Cache, SIZE},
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
            Command::Copy => Some(Message::CopyPath(self.preview)),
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
        let width = if self.menu == Menu::Recent {
            340.
        } else {
            224.
        };
        let menu = column(items.into_iter().enumerate().map(|(i, item)| {
            let label = match item.command {
                Command::Show(_) => format!("{}   ›", item.label),
                _ => item.label,
            };
            button(text(label).size(14).wrapping(text::Wrapping::None))
                .width(Fill)
                .height(32)
                .style(if focus == Some(i) {
                    button::primary
                } else {
                    button::background
                })
                .on_press_maybe(self.message(item.command).filter(|_| item.enabled))
                .into()
        }));
        let popup = container(scrollable(menu).id("viewer-menu"))
            .height(height)
            .width(width)
            .padding(4)
            .style(container::bordered_box);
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

pub fn view(
    viewer: &Viewer,
    preview: bool,
    width: f32,
    icons: &Cache<image::Handle>,
    focus: Option<&Command>,
) -> Element<'static, Message> {
    let mut bar = row![].align_y(Alignment::Center).spacing(3);
    let items = viewer.toolbar(preview, width);
    let focus = focus.and_then(|cmd| focus_index(&items, cmd));
    for (i, item) in items.into_iter().enumerate() {
        if item.command == Command::Label {
            bar = bar.push(text(item.label).size(14));
            continue;
        }
        let x = match item.command {
            Command::Show(Menu::More) => {
                bar = bar.push(space().width(Fill));
                width
            }
            Command::Show(Menu::Recent) => 112.,
            Command::Show(Menu::Sort) => 175.,
            _ => 135.,
        };
        let popup = Popup {
            preview,
            menu: Menu::More,
            position: Point::new(x, 44.),
        };
        let primary = item.command == Command::Run(Action::Folder);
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
                        .style(if focus == Some(i) {
                            button::secondary
                        } else {
                            button::text
                        })
                        .on_press_maybe(message),
                    text(item.label).size(13),
                    tooltip::Position::Bottom,
                )
                .style(container::bordered_box)
                .gap(5),
            );
        } else {
            bar = bar.push(
                button(text(item.label).size(14))
                    .padding([7, 10])
                    .style(if focus == Some(i) {
                        button::secondary
                    } else if primary {
                        button::primary
                    } else {
                        button::text
                    })
                    .on_press_maybe(message),
            );
        }
    }
    bar.into()
}
