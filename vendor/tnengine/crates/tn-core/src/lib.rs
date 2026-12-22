//! Конфигурация и локализация приложений. Ядру не требуется графическая сессия.
mod config;
pub mod forms;
pub mod i18n;
mod paths;
mod store;

pub use config::{Accent, Density, Palette, Preferences, Theme, ThemeMode};
pub use forms::{Form, Rule, ValidationError};
pub use paths::{AppInfo, AppPaths};
pub use store::{Load, SettingsStore, write_json};

/// Устанавливает журнал предупреждений в stderr, если приложение ещё не выбрало свой.
pub fn init_logging() {
    struct Console;
    impl log::Log for Console {
        fn enabled(&self, meta: &log::Metadata<'_>) -> bool {
            meta.level() <= log::Level::Warn
        }
        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata()) {
                eprintln!("[{} {}] {}", record.level(), record.target(), record.args());
            }
        }
        fn flush(&self) {}
    }
    if log::set_logger(&Console).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
}
