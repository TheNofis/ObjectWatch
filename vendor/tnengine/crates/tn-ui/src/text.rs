//! Доступ к языковым ресурсам из представлений.
use gpui::{App, Global, SharedString};
use tn_core::i18n::{Catalog, FluentArgs};

/// Подписывайтесь на этот глобальный объект для обновления сохранённых подписей.
pub struct Translations(pub Catalog);
impl Global for Translations {}

/// Возвращает перевод из активного каталога.
pub fn tr(cx: &App, key: &str) -> SharedString {
    cx.global::<Translations>().0.text(key).into()
}

/// Перевод с аргументами Fluent.
pub fn tr_args(cx: &App, key: &str, args: &FluentArgs<'_>) -> SharedString {
    cx.global::<Translations>().0.format(key, Some(args)).into()
}
