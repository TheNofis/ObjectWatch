//! Ресурсы Fluent для движка и прикладных модулей.
pub use fluent_bundle::FluentArgs;
use fluent_bundle::{FluentBundle, FluentResource};
use fluent_syntax::ast::Entry;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use unic_langid::LanguageIdentifier;

const BASE: [(&str, &str); 2] = [
    ("en", include_str!("../locales/en.ftl")),
    ("ru", include_str!("../locales/ru.ftl")),
];

/// Каталог сообщений. Загружается один раз, язык переключается без перечитывания файлов.
pub struct Catalog {
    bundles: BTreeMap<String, FluentBundle<FluentResource>>,
    keys: BTreeSet<String>,
    current: String,
}

impl Catalog {
    /// Добавляет пары (языковой тег, текст FTL) к встроенным ресурсам.
    /// Возвращает ошибку для дубликатов или синтаксических ошибок.
    pub fn new(resources: &[(&str, &str)]) -> io::Result<Self> {
        let mut bundles = BTreeMap::new();
        let mut keys = BTreeSet::new();
        for (locale, ftl) in BASE.into_iter().chain(resources.iter().copied()) {
            let error = |msg: String| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Fluent [{locale}]: {msg}"),
                )
            };
            let id: LanguageIdentifier = locale
                .parse()
                .map_err(|_| error("invalid language tag".into()))?;
            let resource = FluentResource::try_new(ftl.to_owned())
                .map_err(|(_, errors)| error(format!("{errors:?}")))?;
            for entry in resource.entries() {
                if let Entry::Message(message) = entry {
                    keys.insert(message.id.name.to_string());
                }
            }
            let bundle = bundles
                .entry(id.to_string())
                .or_insert_with(|| FluentBundle::new(vec![id]));
            bundle
                .add_resource(resource)
                .map_err(|errors| error(format!("{errors:?}")))?;
        }
        let mut catalog = Self {
            bundles,
            keys,
            current: "en".into(),
        };
        catalog.select(None);
        Ok(catalog)
    }

    /// Выбирает точный тег, базовый язык либо английский. Без тега читает язык ОС.
    pub fn select(&mut self, tag: Option<&str>) {
        let requested = tag
            .map(String::from)
            .or_else(sys_locale::get_locale)
            .unwrap_or_default();
        let id = requested
            .replace('_', "-")
            .parse::<LanguageIdentifier>()
            .ok();
        self.current = id
            .and_then(|id| {
                [id.to_string(), id.language.to_string()]
                    .into_iter()
                    .find(|k| self.bundles.contains_key(k))
            })
            .unwrap_or_else(|| "en".into());
    }

    /// Фактически используемый языковой тег.
    pub fn language(&self) -> &str {
        &self.current
    }

    /// Все зарегистрированные языки в стабильном порядке.
    pub fn languages(&self) -> impl Iterator<Item = &str> {
        self.bundles.keys().map(String::as_str)
    }

    /// Ключи без перевода для данного языка, до применения резервных переводов.
    pub fn missing(&self, language: &str) -> Vec<&str> {
        let bundle = self.bundles.get(language);
        self.keys
            .iter()
            .map(String::as_str)
            .filter(|key| {
                bundle
                    .and_then(|b| b.get_message(key))
                    .and_then(|msg| msg.value())
                    .is_none()
            })
            .collect()
    }

    /// Перевод сообщения без переменных.
    pub fn text(&self, key: &str) -> String {
        self.format(key, None)
    }

    /// Подстановка переменных и обработка множественных чисел.
    /// Резервный порядок — базовый язык, английский, затем сам ключ.
    pub fn format(&self, key: &str, args: Option<&FluentArgs<'_>>) -> String {
        let local = self.bundles.get(self.language());
        let base = self.language().split_once('-').map(|(lang, _)| lang);
        let regional = base
            .filter(|&lang| lang != "en")
            .and_then(|lang| self.bundles.get(lang));
        let english = (self.language() != "en").then(|| &self.bundles["en"]);
        for bundle in local.into_iter().chain(regional).chain(english) {
            if let Some(msg) = bundle.get_message(key)
                && let Some(pattern) = msg.value()
            {
                let mut errors = Vec::new();
                let translated = bundle.format_pattern(pattern, args, &mut errors);
                if errors.is_empty() {
                    return translated.into_owned();
                }
                log::warn!("Fluent: cannot format {key}");
            }
        }
        key.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builtins_are_complete() {
        let c = Catalog::new(&[]).unwrap();
        for lang in c.languages() {
            assert!(c.missing(lang).is_empty());
        }
    }
    #[test]
    fn switching_and_fallback() {
        let mut c = Catalog::new(&[("en", "app-name = My app"), ("de", "my-key = Hallo")]).unwrap();
        c.select(Some("ru_RU"));
        assert_eq!(c.text("tn-settings"), "Настройки");
        assert_eq!(c.text("app-name"), "My app");
        assert!(c.missing("ru").contains(&"app-name"));
        c.select(Some("de-AT"));
        assert_eq!(c.text("my-key"), "Hallo");
        c.select(Some("zz"));
        assert_eq!(c.text("tn-settings"), "Settings");
        assert_eq!(c.text("unknown"), "unknown");
    }
    #[test]
    fn regional_catalog_falls_back_per_message() {
        let mut catalog =
            Catalog::new(&[("ru-RU", "app-name = Пример"), ("en", "app-extra = Extra")]).unwrap();
        catalog.select(Some("ru_RU"));
        assert_eq!(catalog.text("app-name"), "Пример");
        assert_eq!(catalog.text("tn-settings"), "Настройки");
        assert_eq!(catalog.text("app-extra"), "Extra");
    }
    #[test]
    fn rejects_bad_syntax_and_duplicates() {
        assert!(Catalog::new(&[("ru", "= bad")]).is_err());
        assert!(Catalog::new(&[("ru", "tn-settings = bad")]).is_err());
    }
    #[test]
    fn russian_plural_categories() {
        let mut c = Catalog::new(&[(
            "ru",
            "files = { $count ->
    [one] файл
    [few] файла
   *[other] файлов
}",
        )])
        .unwrap();
        c.select(Some("ru"));
        for (n, expected) in [(1, "файл"), (22, "файла"), (11, "файлов")] {
            let mut args = FluentArgs::new();
            args.set("count", n);
            assert_eq!(c.format("files", Some(&args)), expected);
        }
    }
}
