use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Источник яркости интерфейса.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// Следовать системному режиму.
    #[default]
    System,
    /// Всегда светлый.
    Light,
    /// Всегда тёмный.
    Dark,
}

/// Семейство фоновых цветов.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    /// Нейтральная серая.
    #[default]
    Graphite,
    /// Серо-голубая.
    Slate,
    /// Глубокая синяя.
    Midnight,
    /// Тёплая песочная.
    Warm,
}

/// Акцент для действий, фокуса и выделения.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    /// Синий.
    #[default]
    Blue,
    /// Янтарный.
    Amber,
    /// Зелёный.
    Green,
    /// Фиолетовый.
    Violet,
    /// Розовый.
    Rose,
    /// Бирюзовый.
    Teal,
    /// Коралловый.
    Coral,
}

/// Плотность элементов управления.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    /// Узкие строки.
    Compact,
    /// Обычные строки.
    #[default]
    Normal,
    /// Увеличенные отступы.
    Comfortable,
}

/// Параметры темы без привязки к графическому движку.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Яркость.
    pub mode: ThemeMode,
    /// Фоны и границы.
    pub palette: Palette,
    /// Цвет активных элементов.
    pub accent: Accent,
    /// Плотность интерфейса.
    pub density: Density,
    /// Базовый размер в логических пикселях, 12–20.
    pub font_size: u8,
    /// Разрешить анимацию.
    pub animations: bool,
}
impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: ThemeMode::System,
            palette: Palette::Graphite,
            accent: Accent::Blue,
            density: Density::Normal,
            font_size: 15,
            animations: true,
        }
    }
}
impl Theme {
    /// Начальная тема приложения.
    pub fn new() -> Self {
        Self::default()
    }
    /// Выбирает семейство цветов.
    pub fn palette(mut self, value: Palette) -> Self {
        self.palette = value;
        self
    }
    /// Выбирает акцент.
    pub fn accent(mut self, value: Accent) -> Self {
        self.accent = value;
        self
    }
    /// Выбирает режим яркости.
    pub fn mode(mut self, value: ThemeMode) -> Self {
        self.mode = value;
        self
    }
}

/// Общие настройки одного приложения.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Оформление.
    pub theme: Theme,
    /// Языковой тег. Отсутствие значения означает язык ОС.
    pub language: Option<String>,
    /// Дополнительные переключатели приложения. Здесь нельзя хранить секреты.
    pub switches: BTreeMap<String, bool>,
}

impl Preferences {
    /// Ограничивает масштаб читаемым диапазоном.
    pub fn normalize(&mut self) {
        self.theme.font_size = self.theme.font_size.clamp(12, 20);
    }
}
