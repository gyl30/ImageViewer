use iced::{
    Event, event,
    keyboard::{Event as KeyEvent, Key, key::Named},
    window,
};

use crate::Message;

pub fn translate(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    use window::Event as Window;
    match event {
        #[cfg(target_os = "linux")]
        Event::Window(e @ (Window::Focused | Window::Unfocused)) => Some(Message::Accessibility(
            id,
            crate::accessibility::Event::Focus(matches!(e, Window::Focused)),
        )),
        Event::Window(Window::Moved(p)) => Some(Message::Moved(id, p)),
        Event::Window(Window::Rescaled(scale)) => Some(Message::Rescaled(id, scale)),
        Event::Window(Window::CloseRequested) => Some(Message::Close(id)),
        Event::Window(Window::Opened { size, .. } | Window::Resized(size)) => {
            Some(Message::Resized(id, size))
        }
        Event::Window(Window::FileHovered(_)) => Some(Message::DragEntered(id)),
        Event::Window(Window::FileDropped(path)) => Some(Message::Dropped(id, path)),
        Event::Keyboard(KeyEvent::KeyReleased {
            key: key @ Key::Named(Named::Home | Named::End),
            modifiers,
            ..
        }) if status == event::Status::Ignored && modifiers.is_empty() => {
            Some(Message::BoundaryReleased(id, shortcut(key)?))
        }
        Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, .. })
            if status == event::Status::Ignored =>
        {
            Some(Message::Key(id, shortcut(key)?, modifiers))
        }
        _ => None,
    }
}

fn shortcut(key: Key) -> Option<String> {
    let name = match key {
        Key::Character(c) => return Some(c.to_lowercase()),
        Key::Named(named) => match named {
            Named::ArrowUp => "up",
            Named::ArrowDown => "down",
            Named::ArrowLeft => "left",
            Named::ArrowRight => "right",
            Named::Tab => "tab",
            Named::Enter => "enter",
            Named::Space => "space",
            Named::Backspace => "backspace",
            Named::Escape => "escape",
            Named::Home => "home",
            Named::End => "end",
            Named::Delete => "delete",
            Named::PageUp => "pageup",
            Named::PageDown => "pagedown",
            Named::F5 => "f5",
            Named::F10 => "f10",
            Named::ContextMenu => "menu",
            Named::F11 => "f11",
            _ => return None,
        },
        _ => return None,
    };
    Some(name.to_owned())
}
