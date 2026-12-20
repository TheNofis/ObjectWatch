#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod workspace;

use gpui::{prelude::*, *};
use gpui_component::{Root, Theme, ThemeMode, TitleBar};
use workspace::Workspace;

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let _guard = runtime.enter();
    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            gpui_component::init(cx);
            // Let the file list handle Tab before the root advances keyboard focus.
            cx.bind_keys([KeyBinding::new("tab", NoAction, Some("FilePanes"))]);
            #[cfg(not(target_os = "macos"))]
            cx.bind_keys([KeyBinding::new(
                "ctrl-shift-z",
                gpui_component::input::Redo,
                Some("Input"),
            )]);
            gpui_component::set_locale("en");
            Theme::change(ThemeMode::Dark, None, cx);
            Theme::update(cx, |theme| {
                let colors = &mut theme.colors;
                colors.primary = rgb(workspace::AMBER).into();
                colors.primary_hover = rgb(0xffcf79).into();
                colors.primary_active = rgb(0xe4a139).into();
                colors.primary_foreground = rgb(0x211708).into();
                colors.ring = colors.primary;
                colors.caret = colors.primary;
                colors.selection = colors.primary.opacity(0.32);
                colors.background = rgb(workspace::BG).into();
                colors.foreground = rgb(workspace::INK).into();
                colors.border = rgb(workspace::LINE).into();
                colors.button_primary = colors.primary;
                colors.button_primary_hover = colors.primary_hover;
                colors.button_primary_active = colors.primary_active;
                colors.button_primary_foreground = colors.primary_foreground;
                colors.popover = rgb(workspace::BAR).into();
                colors.accent = rgb(0x303339).into();
                colors.muted = rgb(0x25282c).into();
                colors.muted_foreground = rgb(workspace::SUB).into();
                colors.tab_foreground = colors.muted_foreground;
                colors.tab_active_foreground = colors.primary;
                let editor = &mut std::sync::Arc::make_mut(&mut theme.highlight_theme).style;
                editor.editor_background = Some(colors.background);
                editor.editor_gutter_background = Some(rgb(0x191b1f).into());
                editor.editor_active_line = Some(rgb(0x24282e).into());
            });
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(860.), px(560.))),
                    app_id: Some("ObjectWatch".into()),
                    window_decorations: Some(WindowDecorations::Client),
                    titlebar: Some(TitlebarOptions {
                        title: Some("ObjectWatch".into()),
                        ..TitleBar::title_bar_options()
                    }),
                    ..TitleBar::window_options()
                },
                |window, cx| {
                    let view = cx.new(|cx| Workspace::new(window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
