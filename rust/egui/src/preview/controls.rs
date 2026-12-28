use super::view::{Change, Mode};
use eframe::egui::{Event, Key};
use imageviewer_core::viewer::{Action, Command as SharedCommand};

pub(super) enum Command {
    Back,
    Previous,
    Next,
    First,
    Last,
    View(Change),
    Scroll(Key),
    Fullscreen,
    Play,
    SetTheme(imageviewer_core::theme::Theme),
    Interval(u32),
    CustomInterval,
    Loop,
    Help,
    Copy,
    Reveal,
    Trash,
}

use Command::*;

pub(super) fn shortcut(event: &Event, fullscreen: bool) -> Option<Command> {
    let Event::Key {
        key,
        modifiers,
        pressed: true,
        ..
    } = event
    else {
        return None;
    };
    let ctrl = modifiers.command || modifiers.ctrl;
    Some(match (key, ctrl, modifiers.shift) {
        (Key::ArrowLeft | Key::Backspace, _, _) => Previous,
        (Key::ArrowRight | Key::Space, _, _) => Next,
        (Key::Home, _, _) => First,
        (Key::End, _, _) => Last,
        (Key::Escape, _, _) if fullscreen => Fullscreen,
        (Key::Escape, _, _) => Back,
        _ if modifiers.alt => return None,
        (Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown, false, false) => Scroll(*key),
        (Key::H, true, true) => View(Change::Vertical),
        (Key::H, true, false) => View(Change::Horizontal),
        (Key::L, true, false) => View(Change::Left),
        (Key::R, true, false) => View(Change::Right),
        (Key::Num0, _, false) => View(Change::Mode(Mode::Fit)),
        (Key::Num1, true, false) => View(Change::Mode(Mode::Actual)),
        (Key::Num2, true, false) => View(Change::Mode(Mode::Width)),
        (Key::Plus, _, _) => View(Change::Zoom(1.2)),
        (Key::Equals, _, _) if !ctrl || modifiers.shift => View(Change::Zoom(1.2)),
        (Key::Minus, _, false) => View(Change::Zoom(1. / 1.2)),
        (Key::H, false, false) => Previous,
        (Key::L, false, false) => Next,
        (Key::Q, false, false) => Back,
        (Key::F11 | Key::F, false, false) => Fullscreen,
        (Key::F1, false, false) => Help,
        (Key::F5, false, false) => Play,
        (Key::Delete, false, false) => Trash,
        _ => return None,
    })
}

pub(super) fn from_control(cmd: SharedCommand) -> Option<Command> {
    Some(match cmd {
        SharedCommand::Copy(_) => Copy,
        SharedCommand::Run(action) => match action {
            Action::Close => Back,
            Action::Previous => Previous,
            Action::Next => Next,
            Action::Zoom(factor) => View(Change::Zoom(factor)),
            Action::Fit => View(Change::Mode(Mode::Fit)),
            Action::Original => View(Change::Mode(Mode::Actual)),
            Action::FitWidth => View(Change::Mode(Mode::Width)),
            Action::RotateLeft => View(Change::Left),
            Action::RotateRight => View(Change::Right),
            Action::FlipH => View(Change::Horizontal),
            Action::FlipV => View(Change::Vertical),
            Action::Slideshow => Play,
            Action::Fullscreen => Fullscreen,
            Action::Reveal => Reveal,
            Action::Trash => Trash,
            Action::SetTheme(theme) => SetTheme(theme),
            Action::Interval(seconds) => Interval(seconds),
            Action::CustomInterval => CustomInterval,
            Action::Loop => Loop,
            Action::Help(_) => Help,
            _ => return None,
        },
        _ => return None,
    })
}
