//! Визуальный язык и компоненты TNEngine.
pub use gpui;
pub use gpui_component as components;
pub use gpui_kit_assets as assets;
pub mod theme;
pub use theme::{Colors, Tokens, tokens};
mod choices;
pub use choices::{Toolbar, choice_group, choice_pairs};
mod forms;
pub use forms::{FormInputs, FormSubmit};
mod glide;
pub use glide::{Glide, ink};
/// Плавный переход значения между кадрами. Учитывает системное ограничение движения.
pub use gpui_base::{Transition, spring, transition};
mod text;
mod widgets;

pub use text::{Translations, tr, tr_args};
pub use widgets::*;
