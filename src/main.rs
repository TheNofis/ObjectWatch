#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod workspace;

use tnengine::{
    components::TitleBar,
    gpui::{KeyBinding, NoAction, TitlebarOptions, WindowDecorations},
    prelude::*,
};
use workspace::Workspace;

const EN: &str = include_str!("../locales/en.ftl");
const RU: &str = include_str!("../locales/ru.ftl");
const APP_ID: &str = "ObjectWatch";

fn defaults() -> Preferences {
    Preferences {
        language: Some("en".into()),
        theme: Theme {
            mode: ThemeMode::Dark,
            accent: Accent::Amber,
            font_size: 14,
            ..Theme::default()
        },
        ..Preferences::default()
    }
}

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let _guard = runtime.enter();
    Application::new(APP_ID)
        .id(APP_ID)
        .version(env!("CARGO_PKG_VERSION"))
        .defaults(defaults())
        .locale("en", EN)
        .locale("ru", RU)
        .size(1440., 900.)
        .min_size(860., 560.)
        .configure_window(|options, cx| {
            options.window_decorations = Some(WindowDecorations::Client);
            options.app_owns_titlebar_drag = TitleBar::window_options().app_owns_titlebar_drag;
            options.titlebar = Some(TitlebarOptions {
                title: Some(APP_ID.into()),
                ..TitleBar::title_bar_options()
            });
            // Панели обрабатывают Tab до стандартного перехода фокуса.
            cx.bind_keys([KeyBinding::new("tab", NoAction, Some("FilePanes"))]);
            #[cfg(not(target_os = "macos"))]
            cx.bind_keys([KeyBinding::new(
                "ctrl-shift-z",
                tnengine::components::input::Redo,
                Some("Input"),
            )]);
        })
        .run(Workspace::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_locales_cover_the_workspace_and_engine() {
        let catalog = tnengine::core::i18n::Catalog::new(&[("en", EN), ("ru", RU)]).unwrap();
        for language in ["ru", "en"] {
            assert_eq!(catalog.missing(language), Vec::<&str>::new());
        }
    }

    #[test]
    fn first_launch_preserves_the_original_workspace_defaults() {
        let prefs = defaults();
        assert_eq!(APP_ID, "ObjectWatch");
        assert_eq!(prefs.language.as_deref(), Some("en"));
        assert_eq!(prefs.theme.mode, ThemeMode::Dark);
        assert_eq!(prefs.theme.accent, Accent::Amber);
        assert_eq!(prefs.theme.font_size, 14);
        assert!(prefs.switches.is_empty());
    }
}
