use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, HasPopup, Node,
    NodeId, Role, Tree, TreeId, TreeUpdate,
};
use accesskit_unix::Adapter;
use iced::{Task, futures::channel::mpsc, window};
use imageviewer_core::viewer::{Action as ViewerAction, Command, Menu, Viewer, focus_index};

use crate::{App, Message};

#[derive(Debug, Clone)]
pub enum Event {
    Refresh,
    Focus(bool),
    Click(NodeId),
}

#[derive(Clone)]
struct Handler(mpsc::UnboundedSender<Event>);

impl ActivationHandler for Handler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let _ = self.0.unbounded_send(Event::Refresh);
        None
    }
}

impl ActionHandler for Handler {
    fn do_action(&mut self, request: ActionRequest) {
        if request.action == Action::Click && request.target_tree == TreeId::ROOT {
            let _ = self.0.unbounded_send(Event::Click(request.target_node));
        }
    }
}

impl DeactivationHandler for Handler {
    fn deactivate_accessibility(&mut self) {}
}

pub struct Accessibility {
    adapter: Adapter,
    buttons: Vec<(NodeId, Option<Command>)>,
    next: u64,
}

impl Accessibility {
    pub fn open(id: window::Id) -> (Self, Task<Message>) {
        let (send, events) = mpsc::unbounded();
        let handler = Handler(send);
        let adapter = Adapter::new(handler.clone(), handler.clone(), handler);
        (
            Self {
                adapter,
                buttons: Vec::new(),
                next: 5,
            },
            Task::run(events, move |event| Message::Accessibility(id, event)),
        )
    }

    pub fn event(&mut self, event: Event) -> Option<Command> {
        match event {
            Event::Refresh => {}
            Event::Focus(focused) => self.adapter.update_window_focus_state(focused),
            Event::Click(id) => {
                return self
                    .buttons
                    .iter()
                    .find(|b| b.0 == id)
                    .and_then(|b| b.1.clone());
            }
        }
        None
    }

    fn sync(
        &mut self,
        viewer: &Viewer,
        preview: bool,
        width: f32,
        bars: bool,
        menu: Option<Menu>,
        cursor: Option<&Command>,
    ) {
        let previous = std::mem::take(&mut self.buttons);
        self.adapter.update_if_active(|| {
            let mut root = Node::new(Role::Window);
            root.set_label(viewer.title(preview));
            let mut tree = TreeUpdate {
                nodes: Vec::new(),
                tree: Some(Tree::new(NodeId(0))),
                tree_id: TreeId::ROOT,
                focus: NodeId(0),
            };
            let mut actions = Vec::new();
            let mut add = |tree: &mut TreeUpdate,
                           group: &mut Node,
                           mut node: Node,
                           command: Option<Command>,
                           focused: bool| {
                let id = match previous.get(actions.len()) {
                    Some((id, old)) if *old == command => *id,
                    _ => {
                        self.next += 1;
                        NodeId(self.next)
                    }
                };
                if command.is_some() {
                    node.add_action(Action::Click);
                }
                actions.push((id, command));
                if focused {
                    tree.focus = id;
                }
                group.push_child(id);
                tree.nodes.push((id, node));
            };
            if let Some(dialog) = viewer.dialog() {
                if dialog.preview == preview {
                    let mut group = Node::new(Role::Dialog);
                    group.set_modal();
                    group.set_label(dialog.title());
                    let mut description = Node::new(Role::Label);
                    let text = if let Some(rows) = dialog.rows() {
                        rows.map(|(scope, action, keys)| format!("{scope}  {action}  {keys}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        dialog.body()
                    };
                    description.set_value(text);
                    add(&mut tree, &mut group, description, None, false);
                    if let Some(picker) = dialog.picker() {
                        for item in picker.navigation().into_iter().chain(picker.rows()) {
                            let mut node = Node::new(Role::Button);
                            node.set_label(item.label);
                            add(
                                &mut tree,
                                &mut group,
                                node,
                                Some(Command::Run(ViewerAction::Pick(item.action))),
                                item.selected,
                            );
                        }
                    }
                    for &(alternate, label) in dialog.buttons() {
                        let mut node = Node::new(Role::Button);
                        node.set_label(label);
                        add(
                            &mut tree,
                            &mut group,
                            node,
                            Some(Command::Run(ViewerAction::Respond(alternate))),
                            alternate == dialog.alternate,
                        );
                    }
                    root.push_child(NodeId(1));
                    tree.nodes.push((NodeId(1), group));
                }
            } else if bars {
                for popup in std::iter::once(None).chain(menu.map(Some)) {
                    let (group_id, mut group, items) = match popup {
                        None => (
                            NodeId(3),
                            Node::new(Role::Toolbar),
                            viewer.toolbar(
                                preview,
                                crate::frame::available(
                                    width,
                                    preview && viewer.fullscreen(),
                                    viewer.theme(),
                                ),
                            ),
                        ),
                        Some(m) => (NodeId(4), Node::new(Role::Menu), viewer.menu(m, preview)),
                    };
                    group.set_label(if preview { "预览" } else { "图库" });
                    let focus = cursor
                        .filter(|_| popup == menu)
                        .and_then(|cmd| focus_index(&items, cmd));
                    for (i, tool) in items.into_iter().enumerate() {
                        let mut node = Node::new(if tool.command == Command::Label {
                            Role::Label
                        } else if popup.is_some() {
                            Role::MenuItem
                        } else {
                            Role::Button
                        });
                        if tool.command == Command::Label {
                            node.set_value(tool.label);
                        } else {
                            node.set_label(tool.label);
                        }
                        if let Command::Show(m) = tool.command {
                            node.set_has_popup(HasPopup::Menu);
                            node.set_expanded(menu == Some(m));
                        }
                        if !tool.enabled && tool.command != Command::Label {
                            node.set_disabled();
                        }
                        add(
                            &mut tree,
                            &mut group,
                            node,
                            tool.enabled.then_some(tool.command),
                            focus == Some(i),
                        );
                    }
                    root.push_child(group_id);
                    tree.nodes.push((group_id, group));
                }
                let mut status = Node::new(Role::Status);
                status.set_label(format!(
                    "{} {}",
                    viewer.status(preview),
                    viewer.status_detail(preview)
                ));
                tree.nodes.push((NodeId(5), status));
                root.push_child(NodeId(5));
            }
            tree.nodes.push((NodeId(0), root));
            self.buttons = actions;
            tree
        });
    }
}

impl App {
    pub fn update_accessibility(&mut self) {
        let controls = self.preview_controls();
        let gallery = self.gallery.id;
        for w in std::iter::once(&mut self.gallery).chain(&mut self.preview) {
            let preview = w.id != gallery;
            let menu = self
                .context
                .filter(|p| p.preview == preview)
                .map(|p| p.menu);
            let focus = self
                .cursor
                .as_ref()
                .filter(|(owner, _)| *owner == preview)
                .map(|(_, cmd)| cmd);
            w.accessibility.sync(
                &self.viewer,
                preview,
                w.size.width,
                !preview || controls,
                menu,
                focus,
            );
        }
    }

    pub fn accessibility_event(&mut self, id: window::Id, event: Event) -> Option<Message> {
        let preview = id != self.gallery.id;
        let window = if preview {
            self.preview.as_mut().filter(|w| w.id == id)?
        } else {
            &mut self.gallery
        };
        let command = window.accessibility.event(event)?;
        self.command_message(preview, command)
    }
}
