use gtk4::{self as gtk, gdk};
use imageviewer_core::theme::Palette;

pub fn install() -> gtk::CssProvider {
    let provider = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    provider
}

pub fn apply(provider: &gtk::CssProvider, dark: bool) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
    let Palette {
        surface,
        raised,
        border,
        text,
        muted,
        accent,
        on_accent,
        disabled,
        scrollbar,
    } = Palette::new(dark);
    provider.load_from_data(&format!("
        window, .toolbar, popover > contents, popover > arrow, tooltip {{
            background: #{surface:06x}; color: #{text:06x}; border-color: #{border:06x};
        }}
        label {{color: inherit;}}
        button {{
            color: #{text:06x}; background: #{raised:06x}; border: 1px solid #{border:06x};
            border-radius: 5px; box-shadow: none; text-shadow: none;
        }}
        .toolbar button, popover button {{background: transparent; border-color: transparent;}}
        .gallery-toolbar {{padding-top: 1px; padding-bottom: 1px;}}
        .toolbar button {{min-width: 20px; padding: 5px 7px;}}
        button:hover, .toolbar button:hover, popover button:hover {{background: #{raised:06x};}}
        button:active, button:checked, .toolbar button:active, .toolbar button:checked {{background: #{border:06x};}}
        button:focus-visible {{outline: 2px solid #{accent:06x}; outline-offset: -2px;}}
        button:disabled {{color: #{disabled:06x};}}
        button.suggested-action {{padding: 7px 20px; background: #{accent:06x}; color: #{on_accent:06x};}}
        button.suggested-action:hover, button.suggested-action:focus-visible {{outline: 2px solid #{text:06x};}}
        .hint {{color: #{muted:06x};}}
        dialog .dialog-action-area {{padding: 8px;}}
        .status {{border-top: 1px solid #{border:06x};}}
        .toolbar {{border-bottom: 1px solid #{border:06x};}}
        progressbar trough {{background: #{raised:06x};}}
        progressbar progress {{background: #{accent:06x};}}
        scrollbar slider {{background: #{scrollbar:06x};}}
        scrollbar slider:hover {{background: #{accent:06x};}}
    "));
}
