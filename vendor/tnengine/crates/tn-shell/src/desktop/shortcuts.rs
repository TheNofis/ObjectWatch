use super::{DesktopEvent, Message, Sender, Status, valid_id};
use std::collections::HashSet;

/// Глобальное сочетание ОС. Внутри окна используйте обычный `gpui::KeyBinding`.
pub struct Shortcut {
    id: String,
    description: String,
    trigger: String,
}

impl Shortcut {
    /// Принимает постоянный ID, переведённое описание и комбинацию, например `Ctrl+Shift+K`.
    pub fn new(
        id: impl Into<String>,
        description: impl Into<String>,
        trigger: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            description: description.into(),
            trigger: trigger.into(),
        }
    }
}

pub(super) fn valid(keys: &[Shortcut]) -> bool {
    let mut ids = HashSet::new();
    let mut triggers = HashSet::new();
    keys.iter().all(|key| {
        valid_id(&key.id)
            && ids.insert(&key.id)
            && !key.description.trim().is_empty()
            && !key.trigger.trim().is_empty()
            && triggers.insert(key.trigger.to_ascii_lowercase())
    })
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod native {
    use super::*;
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
    use std::{
        collections::HashMap,
        sync::{LazyLock, Mutex, Once},
    };

    // global-hotkey разрешает установить обработчик лишь один раз за жизнь процесса.
    type Routes = HashMap<u32, (String, Sender<Message>)>;
    static ROUTES: LazyLock<Mutex<Routes>> = LazyLock::new(Mutex::default);
    static INSTALL: Once = Once::new();

    struct Registration {
        manager: GlobalHotKeyManager,
        keys: Vec<HotKey>,
    }

    impl Drop for Registration {
        fn drop(&mut self) {
            for key in &self.keys {
                ROUTES.lock().unwrap().remove(&key.id());
                let _ = self.manager.unregister(*key);
            }
        }
    }

    fn register(keys: Vec<Shortcut>, tx: Sender<Message>) -> Result<Registration, Status> {
        INSTALL.call_once(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                if event.state == HotKeyState::Pressed
                    && let Some((id, sender)) = ROUTES.lock().unwrap().get(&event.id)
                {
                    let _ = sender.try_send(Message::Event(DesktopEvent::Shortcut(id.clone())));
                }
            }));
        });
        let mut registration = Registration {
            manager: GlobalHotKeyManager::new().map_err(|_| Status::Unavailable)?,
            keys: Vec::new(),
        };
        for key in keys {
            let hotkey = key.trigger.parse::<HotKey>().map_err(|_| Status::Invalid)?;
            if ROUTES.lock().unwrap().contains_key(&hotkey.id()) {
                return Err(Status::Conflict);
            }
            registration
                .manager
                .register(hotkey)
                .map_err(|err| match err {
                    global_hotkey::Error::AlreadyRegistered(_) => Status::Conflict,
                    _ => Status::Unavailable,
                })?;
            ROUTES
                .lock()
                .unwrap()
                .insert(hotkey.id(), (key.id, tx.clone()));
            registration.keys.push(hotkey);
        }
        Ok(registration)
    }

    pub(super) async fn serve(keys: Vec<Shortcut>, tx: Sender<Message>) -> Status {
        let events = tx.clone();
        #[cfg(target_os = "linux")]
        let registration = smol::unblock(move || register(keys, events)).await;
        #[cfg(not(target_os = "linux"))]
        let registration = register(keys, events);
        let _registration = match registration {
            Ok(guard) => guard,
            Err(status) => return status,
        };
        let _ = tx.try_send(Message::Status(Status::Ready));
        std::future::pending().await
    }
}

#[cfg(target_os = "linux")]
mod wayland {
    use super::*;
    use ashpd::{
        desktop::global_shortcuts::{GlobalShortcuts, NewShortcut},
        wire::{self, ObjectPath},
    };
    use futures_util::StreamExt;

    // Портал ожидает модификаторы XDG и имя XKB. Запрашиваем выбор у ОС,
    // если для физической клавиши нет очевидного соответствия.
    fn trigger(value: &str) -> Option<String> {
        let mut parts = value.split('+').map(str::trim).collect::<Vec<_>>();
        let key = parts.pop()?;
        let mut result = String::new();
        for part in parts {
            result.push_str(match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "CTRL+",
                "alt" => "ALT+",
                "shift" => "SHIFT+",
                "meta" | "super" => "LOGO+",
                _ => return None,
            });
        }
        let key = key.strip_prefix("Key").unwrap_or(key);
        if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
            result.push_str(&key.to_ascii_lowercase());
        } else if key.starts_with('F')
            && key[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))
        {
            result.push_str(key);
        } else {
            return None;
        }
        Some(result)
    }

    fn matches_session(
        session: &ObjectPath<'_>,
        event_session: &ObjectPath<'_>,
        keys: &[Shortcut],
        id: &str,
    ) -> bool {
        session == event_session && keys.iter().any(|key| key.id == id)
    }

    pub(super) async fn serve(
        keys: Vec<Shortcut>,
        tx: Sender<Message>,
    ) -> Result<Status, ashpd::Error> {
        // Отдельное соединение привязывает сессию к сроку жизни задачи.
        let bus = ashpd::zbus::Connection::session().await?;
        let portal = GlobalShortcuts::with_connection(bus).await?;
        let session = portal.create_session(Default::default()).await?;
        // ashpd не открывает Session::path наружу, но сериализует сессию как
        // стандартный путь D-Bus. Сравниваем его целиком, включая токен.
        let encoded = wire::to_bytes(wire::serialized::Context::new(wire::LE, 0), &session)?;
        let (path, _) = encoded.deserialize::<ObjectPath<'_>>()?;
        let mut events = portal.receive_activated().await?;
        let closed = session.receive_closed().await?;
        futures_util::pin_mut!(closed);
        let requested = keys
            .iter()
            .map(|key| {
                NewShortcut::new(&key.id, &key.description)
                    .preferred_trigger(trigger(&key.trigger).as_deref())
            })
            .collect::<Vec<_>>();
        let bound = portal
            .bind_shortcuts(&session, &requested, None, Default::default())
            .await?
            .response()?;
        if !keys.iter().all(|key| {
            bound
                .shortcuts()
                .iter()
                .any(|shortcut| shortcut.id() == key.id)
        }) {
            return Ok(Status::Unavailable);
        }
        let _ = tx.try_send(Message::Status(Status::Ready));
        smol::future::or(
            async {
                while let Some(event) = events.next().await {
                    if matches_session(&path, &event.session_handle(), &keys, event.shortcut_id()) {
                        let _ = tx.try_send(Message::Event(DesktopEvent::Shortcut(
                            event.shortcut_id().to_owned(),
                        )));
                    }
                }
            },
            async {
                closed.next().await;
            },
        )
        .await;
        Ok(Status::Unavailable)
    }

    #[test]
    fn requires_both_session_and_shortcut_id() {
        let session = ObjectPath::try_from("/session/one").unwrap();
        let other = ObjectPath::try_from("/session/two").unwrap();
        let keys = [Shortcut::new("show", "Show timer", "Ctrl+Shift+F8")];
        assert!(matches_session(&session, &session, &keys, "show"));
        assert!(!matches_session(&session, &other, &keys, "show"));
        assert!(!matches_session(&session, &session, &keys, "hide"));
    }

    #[test]
    fn converts_preferred_triggers_to_xdg() {
        assert_eq!(trigger("Ctrl+Shift+K").as_deref(), Some("CTRL+SHIFT+k"));
        assert_eq!(trigger("Super+F9").as_deref(), Some("LOGO+F9"));
        assert_eq!(trigger("Alt+Unknown"), None);
    }
}

pub(super) async fn run(keys: Vec<Shortcut>, tx: Sender<Message>) -> Status {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value == "wayland")
        {
            return wayland::serve(keys, tx)
                .await
                .unwrap_or(Status::Unavailable);
        }
        if std::env::var_os("DISPLAY").is_none() {
            return Status::Unavailable;
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        native::serve(keys, tx).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (keys, tx);
        Status::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicates_before_registration() {
        let new = |id: &str, key: &str| Shortcut::new(id, "Action", key);
        assert!(valid(&[new("open", "Ctrl+K"), new("close", "Ctrl+W")]));
        assert!(!valid(&[new("open", "Ctrl+K"), new("open", "Ctrl+W")]));
        assert!(!valid(&[new("open", "Ctrl+K"), new("other", "ctrl+k")]));
        assert!(!valid(&[new("", "Ctrl+K")]));
    }
}
