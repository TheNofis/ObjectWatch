//! Последовательное сохранение предпочтений. Начатую запись нельзя отменять
//! при следующем изменении, поскольку старый файл мог бы заменить новый.
use crate::{SaveState, Session};
use gpui::{AnyWindowHandle, App, AppContext, Display, IntoElement, SharedString, Styled, Window};
use gpui_component::{WindowExt, notification::Notification};
use smol::channel::{self, Sender};
use std::io;
use tn_core::Preferences;
use tn_ui::tr;

/// Сообщение о файле настроек для страницы и слоя уведомлений окна.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Notice {
    Recovered,
    ReadOnly,
    Failed,
}

impl Notice {
    pub(crate) fn message(self, cx: &App) -> SharedString {
        let key = match self {
            Self::Recovered => "tn-recovered",
            Self::ReadOnly => "tn-read-only",
            Self::Failed => "tn-save-failed",
        };
        tr(cx, key)
    }

    pub(crate) fn show(self, window: &mut Window, cx: &mut App) {
        let message = self.message(cx);
        let notification = match self {
            Self::Failed => Notification::error(message.clone()),
            Self::Recovered | Self::ReadOnly => Notification::warning(message.clone()),
        };
        // У окна одно актуальное сообщение о настройках, даже при серии правок.
        let notification = notification.id::<Self>().content(move |note, w, cx| {
            // GPUI рисует уведомления поверх диалогов. Пока открыт диалог,
            // освобождаем место и сохраняем предупреждение на странице настроек.
            note.style().display = w.has_active_dialog(cx).then_some(Display::None);
            tn_ui::announcement("tn-save-message", message.clone()).into_any_element()
        });
        window.push_notification(notification, cx);
        cx.global_mut::<Session>().notice_window = Some(window.window_handle());
    }

    pub(crate) fn dismiss_duplicate(self, window: &mut Window, cx: &mut App) {
        let session = cx.global::<Session>();
        if session.notice == Some(self) && session.notice_window == Some(window.window_handle()) {
            cx.global_mut::<Session>().notice_window = None;
            window.remove_notification::<Self>(cx);
        }
    }
}

struct Snapshot {
    revision: u64,
    preferences: Preferences,
}

pub(crate) struct Writer {
    sender: Sender<Snapshot>,
    revision: u64,
    window: AnyWindowHandle,
}

impl Writer {
    fn new(
        mut write: impl FnMut(&Preferences) -> io::Result<()> + Send + 'static,
        window: AnyWindowHandle,
        cx: &mut App,
    ) -> Self {
        let (sender, queue) = channel::bounded::<Snapshot>(1);
        let (completed, results) = channel::bounded(1);
        let mut task = Some(cx.background_spawn(async move {
            while let Ok(snapshot) = queue.recv().await {
                let (next, result) = smol::unblock(move || {
                    let result = write(&snapshot.preferences);
                    (write, result)
                })
                .await;
                write = next;
                let state = match result {
                    Ok(()) => SaveState::Saved,
                    Err(error) => {
                        log::warn!("Failed to save settings: {error}");
                        if error.kind() == io::ErrorKind::Unsupported {
                            SaveState::ReadOnly
                        } else {
                            SaveState::Failed
                        }
                    }
                };
                let _ = completed.force_send((snapshot.revision, state));
                if state == SaveState::ReadOnly {
                    break;
                }
            }
        }));
        // Закрытие канала оставляет приёмнику последний снимок. Время завершения
        // ограничено штатным тайм-аутом GPUI для on_app_quit.
        let shutdown = sender.clone();
        cx.on_app_quit(move |_| {
            shutdown.close();
            let pending = task.take();
            async move {
                if let Some(task) = pending {
                    task.await;
                }
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Ok((revision, state)) = results.recv().await {
                cx.update(|cx| complete(revision, state, cx));
            }
        })
        .detach();
        Self {
            sender,
            revision: 0,
            window,
        }
    }
}

pub(crate) fn save(window: &mut Window, cx: &mut App) {
    let session = cx.global::<Session>();
    if !session.can_save() {
        Notice::ReadOnly.show(window, cx);
        return;
    }
    let handle = window.window_handle();
    if session.writer.is_none() {
        let store = session.store.clone();
        let writer = Writer::new(move |prefs| store.save(prefs), handle, cx);
        cx.global_mut::<Session>().writer = Some(writer);
    }
    let session = cx.global_mut::<Session>();
    let writer = session.writer.as_mut().unwrap();
    writer.window = handle;
    writer.revision += 1;
    // Предыдущая ошибка остаётся видимой до результата повторной записи.
    session.save_state = SaveState::Pending;
    let snapshot = Snapshot {
        revision: writer.revision,
        preferences: session.preferences.clone(),
    };
    if writer.sender.force_send(snapshot).is_err() {
        session.save_state = SaveState::ReadOnly;
        session.notice = Some(Notice::ReadOnly);
        Notice::ReadOnly.show(window, cx);
    }
}

fn complete(revision: u64, state: SaveState, cx: &mut App) {
    let Some(writer) = &cx.global::<Session>().writer else {
        return;
    };
    if state != SaveState::ReadOnly && writer.revision != revision {
        return;
    }
    let handle = writer.window;
    let session = cx.global_mut::<Session>();
    session.save_state = state;
    session.notice = match state {
        SaveState::ReadOnly => Some(Notice::ReadOnly),
        SaveState::Failed => Some(Notice::Failed),
        _ => None,
    };
    if let Some(notice) = session.notice {
        let _ = cx.update_window(handle, |_, window, cx| notice.show(window, cx));
    } else if let Some(handle) = session.notice_window.take() {
        let _ = cx.update_window(handle, |_, window, cx| {
            window.remove_notification::<Notice>(cx)
        });
    }
    cx.refresh_windows();
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
