//! Оболочка приложения и стандартные компоновки TNEngine.
mod application;
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod jobs;
pub mod layout;
mod persistence;
mod runtime;
#[cfg(feature = "updates")]
pub mod updates;

pub use application::{Application, PreparedSession};
pub use gpui_platform as platform;
pub use runtime::{SaveState, Session, preferences};
pub mod settings;
pub use settings::{reset_preferences, update_preferences};
