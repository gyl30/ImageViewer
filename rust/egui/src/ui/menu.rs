//! 菜单内容和键盘顺序来自共享 Controls，锚点和悬停状态只属于当前窗口。
use super::{active_theme, color};
use eframe::egui::{
    self, Align, Button, Context, Event, Id, Key, Layout, Popup, Pos2, Rect, RectAlign, Response,
    Ui,
};
use imageviewer_core::viewer::{Command, Controls, Menu, Navigation, Tool, navigate_controls};

#[derive(Clone, Copy)]
struct State {
    menu: Menu,
    opened: u64,
    anchor: Pos2,
    focus: Option<usize>,
    child: Option<(Menu, Option<usize>)>,
}

fn id(ctx: &Context) -> Id {
    Id::new(("commands", ctx.viewport_id()))
}

pub fn open(ctx: &Context, menu: Menu, anchor: Pos2) {
    let id = id(ctx);
    let opened = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        d.insert_temp(
            id,
            State {
                menu,
                opened,
                anchor,
                focus: None,
                child: None,
            },
        )
    });
    if let Some(focused) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(focused));
    }
    Popup::open_id(ctx, id);
}

pub fn context(response: &Response, item: bool) {
    if response.secondary_clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        open(
            &response.ctx,
            if item {
                Menu::Context
            } else {
                Menu::Background
            },
            pos,
        );
    }
}

fn keyboard(ctx: &Context, controls: &Controls<'_>, state: &mut State) -> Option<Command> {
    let events = ctx.input(|i| i.events.clone());
    for event in events {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            continue;
        };
        if key == Key::ArrowLeft && state.child.take().is_some() {
            continue;
        }
        let (menu, focus) = match &mut state.child {
            Some((menu, index)) => (*menu, index),
            None => (state.menu, &mut state.focus),
        };
        let items = controls.menu(menu, controls.preview.is_some());
        let nav = navigate_controls(
            &items,
            Some(menu),
            *focus,
            &key.name().to_lowercase(),
            modifiers.shift,
        );
        match nav {
            Navigation::Focus(index) => *focus = index,
            Navigation::Activate(Command::Show(child)) => {
                let first = controls
                    .menu(child, controls.preview.is_some())
                    .iter()
                    .position(|t| t.enabled);
                state.child = Some((child, first));
            }
            Navigation::Activate(command) => return Some(command),
            Navigation::Dismiss => {
                Popup::close_id(ctx, id(ctx));
                break;
            }
            Navigation::Pass => {}
        }
    }
    None
}

#[derive(Default)]
struct Selection {
    clicked: Option<Command>,
    hover: Option<usize>,
    anchor: Option<Rect>,
}

fn entries(ui: &mut Ui, menu: Menu, tools: &[Tool], focus: Option<usize>) -> Selection {
    let mut result = Selection::default();
    let width: f32 = if menu == Menu::Recent { 290. } else { 165. };
    let available = ui.ctx().content_rect().size();
    ui.set_width(width.min((available.x - 22.).max(32.)));
    // Popup 会继承同一窗口上一次菜单的高度。新菜单按屏幕重新计算。
    ui.set_max_height((available.y - 24.).max(32.));
    ui.spacing_mut().item_spacing.y = 1.;
    ui.spacing_mut().button_padding.x = 9.;
    let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
    let highlight = ui.visuals().selection;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.with_layout(Layout::top_down_justified(Align::LEFT), |ui| {
            for (i, item) in tools.iter().enumerate() {
                if item.separator_before {
                    ui.separator();
                }
                let active = focus == Some(i);
                let mut button = Button::new(&item.label)
                    .truncate()
                    .frame_when_inactive(active);
                if matches!(item.command, Command::Show(_)) {
                    button = button.shortcut_text("▶");
                }
                if active {
                    button = button.fill(highlight.bg_fill);
                }
                let response = ui
                    .scope(|ui| {
                        if active {
                            ui.visuals_mut().override_text_color = Some(highlight.stroke.color);
                        }
                        ui.add_enabled(item.enabled, button)
                    })
                    .inner;
                if active {
                    result.anchor = Some(response.rect);
                    if !moved {
                        response.scroll_to_me(None);
                    }
                }
                if response.hovered() && (moved || response.clicked()) {
                    result.hover = Some(i);
                }
                if response.clicked_by(egui::PointerButton::Primary) {
                    result.clicked = Some(item.command.clone());
                }
                if let Command::Run(imageviewer_core::viewer::Action::Open(path)) = &item.command {
                    response.on_hover_text(path.display().to_string());
                }
            }
        });
    });
    result
}

pub fn show(ui: &Ui, controls: &Controls<'_>) -> Option<Command> {
    let ctx = ui.ctx();
    let id = id(ctx);
    let preview = controls.preview.is_some();
    if ctx.input(|i| {
        i.focused && i.events.iter().any(|event| {
            matches!(event, Event::Key { key: Key::F10, pressed: true, modifiers, .. } if modifiers.shift_only())
        })
    }) {
        open(ctx, Menu::window(preview), ctx.content_rect().center());
    }
    if !Popup::is_id_open(ctx, id) {
        return None;
    }
    let mut state = ctx.data(|d| d.get_temp::<State>(id))?;
    if ctx.current_pass_index() == 0
        && let Some(cmd) = keyboard(ctx, controls, &mut state)
    {
        Popup::close_id(ctx, id);
        return Some(cmd);
    }
    let theme = active_theme(ctx);
    let frame = egui::Frame::popup(ui.style())
        .inner_margin(4)
        .fill(if theme.is_classic() {
            egui::Color32::WHITE
        } else {
            color(theme.palette().surface)
        });
    let items = controls.menu(state.menu, preview);
    let root = Popup::new(id, ctx.clone(), state.anchor, ui.layer_id())
        .frame(frame)
        .open_memory(None)
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .show(|ui| entries(ui, state.menu, &items, state.focus))?;
    let mut outside = root.response.clicked_elsewhere();
    let mut cmd = root.inner.clicked;
    if let Some(i) = root.inner.hover
        && state.focus != Some(i)
    {
        state.focus = Some(i);
        state.child = match items[i].command {
            Command::Show(menu) => Some((menu, None)),
            _ => None,
        };
        ctx.request_repaint();
    }
    if let Some(Command::Show(menu)) = cmd {
        state.child = Some((menu, None));
        cmd = None;
        ctx.request_repaint();
    }
    if let Some((menu, focus)) = &mut state.child
        && let Some(anchor) = root.inner.anchor
    {
        let items = controls.menu(*menu, preview);
        if let Some(child) = Popup::new(id.with("child"), ctx.clone(), anchor, ui.layer_id())
            .frame(frame)
            .align(RectAlign::RIGHT_START)
            .show(|ui| entries(ui, *menu, &items, *focus))
        {
            outside &= child.response.clicked_elsewhere();
            if let Some(i) = child.inner.hover {
                *focus = Some(i);
                ctx.request_repaint();
            }
            cmd = child.inner.clicked.or(cmd);
        }
    }
    if cmd.is_some()
        || (state.opened != ctx.cumulative_frame_nr()
            && outside
            && ctx.input(|i| i.pointer.primary_clicked()))
    {
        Popup::close_id(ctx, id);
    } else {
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
    cmd
}
