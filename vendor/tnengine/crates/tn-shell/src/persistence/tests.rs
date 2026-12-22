use super::*;
use crate::{preferences, settings, update_preferences};
use gpui::{AsyncApp, Context, IntoElement, QuitMode, Render, WindowHandle};
use gpui_component::Root;
use smol::Timer;
use std::{cell::Cell, fs, path::Path, rc::Rc, sync::mpsc, time::Duration};
use tn_core::{AppInfo, AppPaths, SettingsStore, Theme, i18n::Catalog};
use tn_ui::Translations;

enum Page {
    Empty,
    Settings,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self {
            Self::Empty => gpui::div(),
            Self::Settings => settings::standard_page(cx),
        }
    }
}

fn run(
    path: &Path,
    page: Page,
    test: impl AsyncFnOnce(WindowHandle<Root>, &mut AsyncApp) + 'static,
) {
    let paths = AppPaths {
        config: path.into(),
        data: path.join("data"),
        logs: path.join("logs"),
        cache: path.join("cache"),
    };
    let finished = Rc::new(Cell::new(false));
    let passed = finished.clone();
    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(gpui_kit_assets::AllAssets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.set_global(Translations(Catalog::new(&[]).unwrap()));
            cx.set_global(Session::load(
                AppInfo::new("Test"),
                paths,
                Preferences::default(),
            ));
            let window = cx.open_window(Default::default(), |w, cx| {
                tn_ui::theme::apply_theme(Theme::default(), w, cx);
                let view = cx.new(|_| page);
                cx.new(|cx| Root::new(view, w, cx))
            });
            cx.spawn(async move |cx| {
                let window = window.await.unwrap();
                let ok = smol::future::or(
                    async {
                        test(window, cx).await;
                        true
                    },
                    async {
                        Timer::after(Duration::from_secs(5)).await;
                        false
                    },
                )
                .await;
                passed.set(ok);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(finished.get());
}

async fn wait_for(state: SaveState, cx: &AsyncApp) {
    while cx.update(|cx| cx.global::<Session>().save_state()) != state {
        Timer::after(Duration::from_millis(2)).await;
    }
}

#[test]
fn writes_are_serial_and_quitting_flushes_the_latest_change() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    let (observed, changes) = mpsc::channel();
    run(tmp.path(), Page::Empty, async move |window, cx| {
        let (ready, active) = channel::bounded(1);
        let (release, wait) = mpsc::channel();
        window
            .update(cx, |_, w, cx| {
                let mut first = true;
                let writer = Writer::new(
                    move |prefs| {
                        observed.send(prefs.theme.font_size).unwrap();
                        if first {
                            first = false;
                            ready.try_send(()).unwrap();
                            wait.recv_timeout(Duration::from_secs(2)).unwrap();
                        }
                        store.save(prefs)
                    },
                    w.window_handle(),
                    cx,
                );
                cx.global_mut::<Session>().writer = Some(writer);
                update_preferences(w, cx, |p| p.theme.font_size = 12);
            })
            .unwrap();
        active.recv().await.unwrap();
        window
            .update(cx, |_, w, cx| {
                for size in 13..=20 {
                    update_preferences(w, cx, |p| {
                        p.language = Some("ru".into());
                        p.theme.font_size = size;
                    });
                }
                assert_eq!(preferences(cx).theme.font_size, 20);
                assert_eq!(tr(cx, "tn-settings").as_ref(), "Настройки");
                assert_eq!(cx.global::<Session>().save_state(), SaveState::Pending);
            })
            .unwrap();
        release.send(()).unwrap();
        // Сразу закрыть приложение, не дожидаясь обратного вызова записи.
    });
    let saved = SettingsStore::new(tmp.path())
        .load(&Preferences::default())
        .unwrap();
    assert_eq!(saved.preferences.theme.font_size, 20);
    assert_eq!(saved.preferences.language.as_deref(), Some("ru"));
    assert_eq!(changes.try_iter().collect::<Vec<_>>(), [12, 20]);
}

#[test]
fn can_retry_the_same_values_but_never_overwrite_an_unknown_schema() {
    let tmp = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(tmp.path());
    run(tmp.path(), Page::Empty, async move |window, cx| {
        fs::create_dir(store.path()).unwrap();
        window
            .update(cx, |_, w, cx| {
                update_preferences(w, cx, |p| p.language = Some("ru".into()));
            })
            .unwrap();
        wait_for(SaveState::Failed, cx).await;
        fs::remove_dir(store.path()).unwrap();
        window
            .update(cx, |_, w, cx| {
                assert_eq!(cx.global::<Session>().notice, Some(Notice::Failed));
                assert_eq!(w.notifications(cx).len(), 1);
                settings::retry_save(w, cx);
                assert_eq!(cx.global::<Session>().save_state(), SaveState::Pending);
                assert_eq!(cx.global::<Session>().notice, Some(Notice::Failed));
            })
            .unwrap();
        wait_for(SaveState::Saved, cx).await;
        cx.update(|cx| assert_eq!(cx.global::<Session>().notice, None));
        let saved = store.load(&Preferences::default()).unwrap();
        assert_eq!(saved.preferences.language.as_deref(), Some("ru"));

        let future = br#"{"version":123,"new":true}"#;
        fs::write(store.path(), future).unwrap();
        window
            .update(cx, |_, w, cx| {
                update_preferences(w, cx, |p| p.language = None);
            })
            .unwrap();
        wait_for(SaveState::ReadOnly, cx).await;
        window
            .update(cx, |_, w, cx| {
                assert!(!cx.global::<Session>().can_save());
                settings::retry_save(w, cx);
                for size in 16..=19 {
                    update_preferences(w, cx, |p| p.theme.font_size = size);
                }
                assert_eq!(w.notifications(cx).len(), 1);
                assert_eq!(cx.global::<Session>().notice, Some(Notice::ReadOnly));
                assert_eq!(cx.global::<Session>().save_state(), SaveState::ReadOnly);
            })
            .unwrap();
        assert_eq!(fs::read(store.path()).unwrap(), future);
    });
}

#[test]
fn visible_settings_explain_recovery_without_an_overlay() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(SettingsStore::new(tmp.path()).path(), b"broken").unwrap();
    run(tmp.path(), Page::Settings, async move |window, cx| {
        AnyWindowHandle::from(window)
            .update(cx, |_, w, cx| {
                let notice = cx.global::<Session>().notice.unwrap();
                assert_eq!(notice, Notice::Recovered);
                notice.show(w, cx);
                assert_eq!(
                    cx.global::<Session>().notice_window,
                    Some(w.window_handle())
                );
                w.draw(cx).clear(cx);
            })
            .unwrap();
        cx.update(|cx| {
            let session = cx.global::<Session>();
            assert_eq!(session.notice, Some(Notice::Recovered));
            assert_eq!(session.notice_window, None);
        });
    });
}

#[test]
fn first_background_write_preserves_changes_from_another_session() {
    let tmp = tempfile::tempdir().unwrap();
    let other = SettingsStore::new(tmp.path());
    run(tmp.path(), Page::Empty, async move |window, cx| {
        let mut prefs = other.load(&Preferences::default()).unwrap().preferences;
        prefs.language = Some("ru".into());
        other.save(&prefs).unwrap();
        window
            .update(cx, |_, w, cx| {
                update_preferences(w, cx, |p| p.theme.font_size = 18);
            })
            .unwrap();
        wait_for(SaveState::Saved, cx).await;
        let result = other.load(&Preferences::default()).unwrap().preferences;
        assert_eq!(result.language.as_deref(), Some("ru"));
        assert_eq!(result.theme.font_size, 18);
    });
}
