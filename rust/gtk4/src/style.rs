use gtk4::{self as gtk, gdk};
use imageviewer_core::{
    theme::{Palette, Theme},
    viewer::Viewer,
};

pub struct LiveTheme {
    provider: gtk::CssProvider,
    pending: async_channel::Receiver<()>,
    current: std::cell::Cell<Option<Theme>>,
}

impl LiveTheme {
    pub fn new(viewer: &mut Viewer) -> Self {
        let (wake, pending) = async_channel::bounded(1);
        viewer.watch_updates(move || {
            let _ = wake.try_send(());
        });
        Self {
            provider: install(),
            pending,
            current: Default::default(),
        }
    }

    pub fn sync(&self, theme: Theme) {
        if self.current.replace(Some(theme)) != Some(theme) {
            apply(&self.provider, theme);
        }
    }

    pub async fn notified(&self) {
        wait_for_change(&self.pending).await;
    }

    // GTK 弹窗等待用户输入时主循环暂停，但配色变化仍应立即显示。
    pub async fn wait<T>(
        &self,
        viewer: &mut Viewer,
        input: impl Future<Output = T>,
        mut refresh: impl FnMut(Theme),
    ) -> T {
        futures_lite::future::or(input, async {
            loop {
                self.notified().await;
                if viewer.update_theme() {
                    self.sync(viewer.theme());
                    refresh(viewer.theme());
                }
            }
        })
        .await
    }
}

fn install() -> gtk::CssProvider {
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

fn apply(provider: &gtk::CssProvider, theme: Theme) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(theme.is_dark());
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
    } = theme.palette();
    let classic = match theme {
        Theme::Mac => include_str!("mac.css"),
        Theme::Xp => include_str!("xp.css"),
        _ => "",
    };
    provider.load_from_data(&format!("
        window, .toolbar, popover > contents, popover > arrow, tooltip {{
            background: #{surface:06x}; color: #{text:06x}; border-color: #{border:06x};
        }}
        window.csd, window.solid-csd {{border-radius: 0; border: none; padding: 0; box-shadow: none;}}
        window decoration, popover > contents {{box-shadow: none;}}
        .toolbar {{padding: 2px 6px;}}
        .toolbar .controls button {{min-height: 20px; padding: 6px;}}
        .toolbar button.selected {{background: #{raised:06x}; border-color: #{accent:06x};}}
        .scrim {{background: rgba(0,0,0,0.4);}}
        .shortcut-panel {{background: #{surface:06x}; border: 1px solid #{border:06x};}}
        .shortcut-panel .dialog-action-area {{padding: 0 12px 8px;}}
        .shortcuts {{border: 1px solid #{border:06x};}}
        .shortcuts .header {{font-weight: bold; color: #{text:06x}; background: #{raised:06x}; padding: 5px 10px; min-height: 22px;}}
        .shortcuts .binding {{padding: 4px 10px; min-height: 24px;}}
        .shortcuts .keycap {{background: #{raised:06x}; border: 1px solid #{border:06x};
            border-radius: 4px; padding: 1px 6px; min-width: 10px; min-height: 18px;}}
        popover button {{min-height: 20px; padding: 4px 10px;}}
        label {{color: inherit;}}
        button {{
            color: #{text:06x}; background: #{raised:06x}; border: 1px solid #{border:06x};
            border-radius: 5px; box-shadow: none; text-shadow: none;
        }}
        .toolbar button, popover button {{background: transparent; border-color: transparent;}}
        .gallery-toolbar {{padding-top: 1px; padding-bottom: 1px;}}
        .toolbar button {{min-height: 20px; min-width: 20px; padding: 4px 6px; margin: 0;}}
        button:hover, .toolbar button:hover, popover button:hover {{background: #{raised:06x};}}
        button:active, button:checked, .toolbar button:active, .toolbar button:checked {{background: #{border:06x};}}
        button:focus-visible {{outline: 2px solid #{accent:06x}; outline-offset: -2px;}}
        button:disabled {{color: #{disabled:06x};}}
        .hint {{color: #{muted:06x};}}
        dialog .dialog-action-area {{padding: 8px;}}
        .status {{border-top: 1px solid #{border:06x};}}
        .toolbar {{border-bottom: 1px solid #{border:06x};}}
        progressbar trough {{background: #{raised:06x};}}
        progressbar progress {{background: #{accent:06x};}}
        scrollbar slider {{background: #{scrollbar:06x};}}
        scrollbar slider:hover {{background: #{accent:06x};}}
        {classic}
        button.picker {{padding: 3px 8px; min-height: 22px;}}
        button.picker.selected {{background: #{accent:06x}; color: #{on_accent:06x};}}
    "));
}

// 没有桌面门户时订阅可能直接结束。关闭的通道不能持续唤醒 GTK 主循环。
async fn wait_for_change(pending: &async_channel::Receiver<()>) {
    if pending.recv().await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[test]
fn closed_theme_subscription_does_not_starve_user_input() {
    use futures_lite::future::{block_on, poll_once};
    let (sender, pending) = async_channel::bounded(1);
    sender.try_send(()).unwrap();
    drop(sender);
    assert_eq!(block_on(poll_once(wait_for_change(&pending))), Some(()));
    assert_eq!(block_on(poll_once(wait_for_change(&pending))), None);
}
