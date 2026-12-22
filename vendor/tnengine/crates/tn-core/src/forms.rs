//! Проверка однострочных полей без графической сессии.
//!
//! Идентификатором может быть перечисление или статическая строка. Значения не
//! сериализуются. Сообщение переводится при показе, поэтому язык можно сменить
//! в заполненной форме.
use crate::i18n::{Catalog, FluentArgs};

/// Правило для поля. Пустое значение разрешено, если нет [`Rule::Required`].
pub enum Rule<K> {
    /// Непустая строка после удаления пробелов по краям.
    Required,
    /// Минимальная длина в символах Unicode без крайних пробелов.
    MinLength(usize),
    /// Максимальная длина в символах Unicode без крайних пробелов.
    MaxLength(usize),
    /// Упрощённая проверка вида `name@example.org` для обычных адресов.
    Email,
    /// Целое число в замкнутом диапазоне.
    Integer {
        /// Нижняя граница включительно.
        min: i64,
        /// Верхняя граница включительно.
        max: i64,
    },
    /// Полное совпадение исходных строк, включая пробелы.
    SameAs(K),
    /// Прикладная проверка исходной строки с ключом сообщения Fluent.
    Custom {
        /// Ключ без аргументов в ресурсах приложения.
        key: &'static str,
        /// Предикат успешной проверки.
        valid: fn(&str) -> bool,
    },
}

/// Причина ошибки без значения поля.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ValidationError {
    /// Пустое обязательное поле.
    Required,
    /// Минимально допустимая длина.
    TooShort(usize),
    /// Максимально допустимая длина.
    TooLong(usize),
    /// Адрес электронной почты имеет неверный формат.
    Email,
    /// Значение не является целым числом в указанных границах.
    Integer(i64, i64),
    /// Поля не совпадают.
    Mismatch,
    /// Ключ сообщения прикладной проверки или ответа сервера.
    Custom(&'static str),
}

impl ValidationError {
    /// Формирует сообщение на текущем языке, не включая пользовательский ввод.
    pub fn message(self, catalog: &Catalog) -> String {
        let mut args = FluentArgs::new();
        let key = match self {
            Self::Required => "tn-form-required",
            Self::Email => "tn-form-email",
            Self::Mismatch => "tn-form-mismatch",
            Self::TooShort(n) => {
                args.set("count", n.to_string());
                "tn-form-too-short"
            }
            Self::TooLong(n) => {
                args.set("count", n.to_string());
                "tn-form-too-long"
            }
            Self::Integer(min, max) => {
                args.set("min", min.to_string());
                args.set("max", max.to_string());
                "tn-form-integer"
            }
            Self::Custom(key) => key,
        };
        catalog.format(key, Some(&args))
    }
}

struct Field<K> {
    id: K,
    initial: String,
    value: String,
    rules: Vec<Rule<K>>,
    touched: bool,
    external: Option<ValidationError>,
}

/// Форма с проверками в порядке объявления полей.
/// Все методы, принимающие идентификатор, ожидают поле из [`Self::field`].
pub struct Form<K> {
    fields: Vec<Field<K>>,
}

impl<K> Default for Form<K> {
    fn default() -> Self {
        Self { fields: Vec::new() }
    }
}

impl<K: Copy + Eq> Form<K> {
    /// Пустая форма.
    pub fn new() -> Self {
        Self::default()
    }

    /// Объявляет поле. Повторный идентификатор в схеме считается ошибкой разработчика.
    pub fn field(
        mut self,
        id: K,
        initial: impl Into<String>,
        rules: impl IntoIterator<Item = Rule<K>>,
    ) -> Self {
        assert!(!self.ids().any(|key| key == id), "duplicate form field");
        let initial = initial.into();
        self.fields.push(Field {
            id,
            value: initial.clone(),
            initial,
            rules: rules.into_iter().collect(),
            touched: false,
            external: None,
        });
        self
    }

    /// Идентификаторы в порядке добавления.
    pub fn ids(&self) -> impl Iterator<Item = K> + '_ {
        self.fields.iter().map(|field| field.id)
    }

    fn get(&self, id: K) -> &Field<K> {
        self.fields
            .iter()
            .find(|f| f.id == id)
            .expect("unknown form field")
    }

    fn get_mut(&mut self, id: K) -> &mut Field<K> {
        self.fields
            .iter_mut()
            .find(|f| f.id == id)
            .expect("unknown form field")
    }

    /// Текущее значение без автоматического изменения пробелов.
    pub fn value(&self, id: K) -> &str {
        &self.get(id).value
    }

    /// Изменяет значение. Снимает серверную ошибку только при изменении этого поля.
    pub fn set(&mut self, id: K, value: impl Into<String>) {
        let field = self.get_mut(id);
        let value = value.into();
        if field.value != value {
            field.value = value;
            field.external = None;
        }
    }

    /// Помечает посещённое поле для показа ошибок после потери фокуса.
    pub fn touch(&mut self, id: K) {
        self.get_mut(id).touched = true;
    }

    /// Показывает ошибку сервера и блокирует отправку до изменения значения.
    pub fn set_error(&mut self, id: K, key: &'static str) {
        let field = self.get_mut(id);
        field.external = Some(ValidationError::Custom(key));
        field.touched = true;
    }

    /// Признак обязательного поля для подписи.
    pub fn is_required(&self, id: K) -> bool {
        self.get(id)
            .rules
            .iter()
            .any(|r| matches!(r, Rule::Required))
    }

    /// Значения отличаются от исходных или последних принятых.
    pub fn is_dirty(&self) -> bool {
        self.fields.iter().any(|f| f.initial != f.value)
    }

    /// Ошибка для интерфейса. До посещения поля и первой отправки скрыта.
    pub fn visible_error(&self, id: K) -> Option<ValidationError> {
        if self.get(id).touched {
            self.error(id)
        } else {
            None
        }
    }

    /// Первая ошибка поля, включая ещё скрытую. Зависимые поля проверяются заново.
    pub fn error(&self, id: K) -> Option<ValidationError> {
        let field = self.get(id);
        let raw = field.value.as_str();
        let value = raw.trim();
        if value.is_empty() {
            return self
                .is_required(id)
                .then_some(ValidationError::Required)
                .or(field.external);
        }
        field
            .rules
            .iter()
            .find_map(|rule| match rule {
                Rule::MinLength(n) if value.chars().count() < *n => {
                    Some(ValidationError::TooShort(*n))
                }
                Rule::MaxLength(n) if value.chars().count() > *n => {
                    Some(ValidationError::TooLong(*n))
                }
                Rule::Email if !email(value) => Some(ValidationError::Email),
                Rule::Integer { min, max }
                    if !value
                        .parse::<i64>()
                        .is_ok_and(|n| (*min..=*max).contains(&n)) =>
                {
                    Some(ValidationError::Integer(*min, *max))
                }
                Rule::SameAs(other) if self.value(*other) != raw => Some(ValidationError::Mismatch),
                Rule::Custom { key, valid } if !valid(raw) => Some(ValidationError::Custom(key)),
                _ => None,
            })
            .or(field.external)
    }

    /// Первое неверное поле без изменения видимости ошибок.
    pub fn first_invalid(&self) -> Option<K> {
        self.ids().find(|&id| self.error(id).is_some())
    }

    /// Показывает все ошибки. Возвращает идентификатор для фокуса при неудаче.
    pub fn validate(&mut self) -> Result<(), K> {
        for field in &mut self.fields {
            field.touched = true;
        }
        self.first_invalid().map_or(Ok(()), Err)
    }

    /// После успешного сохранения принимает корректные значения за исходные.
    pub fn accept(&mut self) -> Result<(), K> {
        self.validate()?;
        for field in &mut self.fields {
            field.initial.clone_from(&field.value);
            field.touched = false;
        }
        Ok(())
    }

    /// Восстанавливает исходные значения и скрывает все ошибки.
    pub fn reset(&mut self) {
        for field in &mut self.fields {
            field.value.clone_from(&field.initial);
            field.touched = false;
            field.external = None;
        }
    }
}

fn email(value: &str) -> bool {
    let Some((name, domain)) = value.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && name.len() <= 64
        && value.len() <= 254
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c))
        && domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ValidationError::*;

    #[test]
    fn touched_validation_and_reset() {
        let mut f = Form::new()
            .field(
                "name",
                " ",
                [Rule::MinLength(2), Rule::Required, Rule::MaxLength(3)],
            )
            .field("age", "", [Rule::Integer { min: -2, max: 8 }]);
        assert!(!f.is_dirty());
        assert_eq!(f.first_invalid(), Some("name"));
        assert_eq!(f.visible_error("name"), None);
        f.touch("name");
        assert_eq!(f.visible_error("name"), Some(Required));
        f.set("name", " Ё ");
        assert_eq!(f.visible_error("name"), Some(TooShort(2)));
        f.set("name", "ёжик");
        assert_eq!(f.visible_error("name"), Some(TooLong(3)));
        f.set("age", "9");
        assert_eq!(f.validate(), Err("name"));
        assert_eq!(f.visible_error("age"), Some(Integer(-2, 8)));
        f.set("name", "ёж");
        for bad in ["-3", "12", "2.5", "999999999999999999999999"] {
            f.set("age", bad);
            assert_eq!(f.accept(), Err("age"));
        }
        for good in ["", "-2", "8"] {
            f.set("age", good);
            assert_eq!(f.validate(), Ok(()));
        }
        assert!(f.is_dirty());
        f.accept().unwrap();
        assert!(!f.is_dirty());
        f.set("name", "");
        assert!(f.is_dirty());
        f.reset();
        assert_eq!(f.value("name"), "ёж");
        assert!(!f.is_dirty());
    }

    #[test]
    fn matching_custom_and_server_errors_are_rechecked() {
        let mut f = Form::new()
            .field(
                1,
                "a",
                [Rule::Custom {
                    key: "no-dots",
                    valid: |s| !s.contains('.'),
                }],
            )
            .field(2, "a", [Rule::Required, Rule::SameAs(1)]);
        assert!(f.validate().is_ok());
        f.set(1, ".a");
        assert_eq!(f.error(1), Some(Custom("no-dots")));
        assert_eq!(f.visible_error(2), Some(Mismatch));
        f.set(1, "a");
        assert_eq!(f.visible_error(2), None);
        f.set_error(1, "taken");
        f.set(1, "a");
        assert_eq!(f.validate(), Err(1));
        assert_eq!(f.visible_error(1), Some(Custom("taken")));
        f.set(1, "b");
        assert_eq!(f.validate(), Err(2));
        f.reset();
        assert!(f.validate().is_ok());
    }

    #[test]
    fn email_is_optional_and_accepts_international_domains() {
        let mut f = Form::new().field("address", "", [Rule::Email]);
        for value in ["", "me+tag@example.org", "пользователь@почта.рф"] {
            f.set("address", value);
            assert_eq!(f.error("address"), None);
        }
        for value in [
            "no-at",
            "x@",
            "x@a@b.c",
            "a..b@test.ru",
            "x@-a.b",
            "x@ex ample.org",
            "x@a..b",
        ] {
            f.set("address", value);
            assert_eq!(f.error("address"), Some(Email));
        }
    }

    #[test]
    fn messages_change_language_and_interpolate_bounds() {
        let mut c = Catalog::new(&[]).unwrap();
        for lang in ["ru", "en"] {
            c.select(Some(lang));
            let message = Integer(-20, 75).message(&c);
            assert!(message.contains("-20") && message.contains("75"));
            for e in [TooShort(8), TooLong(8)] {
                assert!(e.message(&c).contains('8'));
            }
            assert_eq!(
                Required.message(&c),
                if lang == "ru" {
                    "Заполните поле."
                } else {
                    "Fill in this field."
                }
            );
        }
    }
}
