use crate::persistence::Notice;
use gpui::{AnyWindowHandle, App, Global};
use tn_core::{AppInfo, AppPaths, Preferences, SettingsStore};

/// Состояние фоновой записи последних изменений настроек.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SaveState {
    /// Несохранённых изменений нет, включая первый запуск без файла.
    Saved,
    /// Последний снимок ещё не записан.
    Pending,
    /// Запись не удалась. Можно повторить без изменения настроек.
    Failed,
    /// Сохранение отключено до перезапуска, например из-за несовместимого формата.
    ReadOnly,
}

/// Глобальное состояние программы. Изменения настроек проходят через оболочку.
pub struct Session {
    /// Метаданные программы.
    pub info: AppInfo,
    /// Каталоги приложения.
    pub paths: AppPaths,
    pub(crate) defaults: Preferences,
    pub(crate) preferences: Preferences,
    pub(crate) save_state: SaveState,
    pub(crate) instance: Option<std::fs::File>,
    pub(crate) store: std::sync::Arc<SettingsStore>,
    pub(crate) writer: Option<crate::persistence::Writer>,
    pub(crate) notice: Option<Notice>,
    pub(crate) notice_window: Option<AnyWindowHandle>,
}

impl Global for Session {}

impl Session {
    pub(crate) fn load(info: AppInfo, paths: AppPaths, mut defaults: Preferences) -> Self {
        defaults.normalize();
        let store = SettingsStore::new(&paths.config);
        let (preferences, save_state, notice) = match store.load(&defaults) {
            Ok(loaded) => (
                loaded.preferences,
                SaveState::Saved,
                loaded.recovered.map(|path| {
                    log::warn!("Settings backup: {}", path.display());
                    Notice::Recovered
                }),
            ),
            Err(err) => {
                log::warn!("Cannot load {}: {err}", store.path().display());
                (
                    defaults.clone(),
                    SaveState::ReadOnly,
                    Some(Notice::ReadOnly),
                )
            }
        };
        Self {
            info,
            paths,
            defaults,
            preferences,
            save_state,
            instance: None,
            store: std::sync::Arc::new(store),
            writer: None,
            notice,
            notice_window: None,
        }
    }

    /// Начальные настройки с учётом выбранной приложением палитры.
    pub fn defaults(&self) -> &Preferences {
        &self.defaults
    }

    /// Возможно ли сохранение текущего формата.
    pub fn can_save(&self) -> bool {
        self.save_state != SaveState::ReadOnly
    }

    /// Нужна ли повторная запись последних изменений.
    pub fn save_state(&self) -> SaveState {
        self.save_state
    }
}

/// Сохранённые предпочтения пользователя или начальные значения программы.
pub fn preferences(cx: &App) -> &Preferences {
    &cx.global::<Session>().preferences
}
