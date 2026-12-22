//! Разрешение темы в цвета и размеры и их передача в gpui-component.
use gpui::{App, Global, Hsla, Pixels, Window, px, rgb};
use gpui_base::Spring;
use gpui_component::{Theme as ComponentTheme, ThemeMode as ComponentMode};
use std::time::Duration;
use tn_core::{Accent, Density, Palette, Theme, ThemeMode};

/// Встроенные палитры в порядке показа в настройках и образцах.
pub const PALETTES: [Palette; 4] = [
    Palette::Graphite,
    Palette::Slate,
    Palette::Midnight,
    Palette::Warm,
];

/// Название палитры, общее для всех языков интерфейса.
pub const fn palette_name(palette: Palette) -> &'static str {
    match palette {
        Palette::Graphite => "Graphite",
        Palette::Slate => "Slate",
        Palette::Midnight => "Midnight",
        Palette::Warm => "Warm",
    }
}

/// Цвет для каждого визуального назначения. Используйте `tokens(cx).colors`.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    /// Рабочая область.
    pub background: Hsla,
    /// Панель или всплывающее окно.
    pub surface: Hsla,
    /// Панель навигации.
    pub sidebar: Hsla,
    /// Фон неактивного элемента управления.
    pub control: Hsla,
    /// Фон под курсором.
    pub hover: Hsla,
    /// Разделитель.
    pub border: Hsla,
    /// Основной текст.
    pub text: Hsla,
    /// Вспомогательный текст.
    pub muted: Hsla,
    /// Активное действие и фокус.
    pub accent: Hsla,
    /// Надпись на акцентной заливке.
    pub on_accent: Hsla,
    /// Выбранная строка.
    pub selected: Hsla,
    /// Успешная операция.
    pub success: Hsla,
    /// Предупреждение.
    pub warning: Hsla,
    /// Ошибка или удаление.
    pub danger: Hsla,
}

/// Цвет акцента для образцов выбора.
pub fn accent_color(accent: Accent, dark: bool) -> Hsla {
    let (light, night) = match accent {
        Accent::Blue => (0x2053ae, 0x8db6ff),
        Accent::Amber => (0x884900, 0xffc267),
        Accent::Green => (0x156334, 0x85d69b),
        Accent::Violet => (0x633bb5, 0xb7a3ff),
        Accent::Rose => (0xa12655, 0xff96b7),
        Accent::Teal => (0x00625c, 0x68ddc6),
    };
    rgb(if dark { night } else { light }).into()
}

impl Colors {
    pub(crate) fn selection_outline(self) -> Hsla {
        self.selected.blend(self.accent.opacity(0.7))
    }

    fn switch_track(self) -> Hsla {
        self.surface.blend(self.text.opacity(0.54))
    }

    /// Вычисляет палитру без создания окна.
    pub fn resolve(theme: Theme, dark: bool) -> Self {
        let [bg, surface, sidebar, ink, muted] = match (theme.palette, dark) {
            (Palette::Graphite, true) => [0x17181b, 0x202126, 0x111215, 0xf4f5f7, 0xa9abb5],
            (Palette::Graphite, false) => [0xf8f8fa, 0xffffff, 0xeeeef1, 0x1c1c23, 0x585965],
            (Palette::Slate, true) => [0x192028, 0x222c36, 0x131a21, 0xf2f6fb, 0xaebccd],
            (Palette::Slate, false) => [0xf4f7fa, 0xffffff, 0xe8edf4, 0x162432, 0x4c5c6e],
            (Palette::Midnight, true) => [0x101629, 0x19213a, 0x0c1121, 0xf0f3ff, 0xaab5d3],
            (Palette::Midnight, false) => [0xf4f5ff, 0xfcfcff, 0xe9ebfa, 0x161b38, 0x52597a],
            (Palette::Warm, true) => [0x211e1a, 0x2a2723, 0x191714, 0xfaf5eb, 0xbfb5a6],
            (Palette::Warm, false) => [0xfaf7f1, 0xfffefa, 0xf1ece2, 0x28241e, 0x615748],
        };
        let background = Hsla::from(rgb(bg));
        let surface = Hsla::from(rgb(surface));
        let text = Hsla::from(rgb(ink));
        let accent = accent_color(theme.accent, dark);
        let shade = |a| surface.blend(text.opacity(a));
        Self {
            background,
            surface,
            sidebar: rgb(sidebar).into(),
            text,
            muted: rgb(muted).into(),
            control: shade(0.055),
            hover: shade(0.10),
            border: shade(0.15),
            accent,
            on_accent: rgb(if dark { 0x10141b } else { 0xffffff }).into(),
            selected: background.blend(accent.opacity(if dark { 0.15 } else { 0.10 })),
            success: accent_color(Accent::Green, dark),
            warning: accent_color(Accent::Amber, dark),
            danger: rgb(if dark { 0xff9696 } else { 0xac2734 }).into(),
        }
    }
}

/// Общая шкала размеров и цвета для текущего режима.
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Семантические цвета.
    pub colors: Colors,
    /// Тёмный режим после учёта настроек системы.
    pub dark: bool,
    /// Высота стандартных элементов управления.
    pub control: Pixels,
    /// Расстояние между соседними элементами.
    pub gap: Pixels,
    /// Внутренний отступ группы.
    pub padding: Pixels,
    /// Скругление кнопок и полей.
    pub radius: Pixels,
    /// Скругление панели.
    pub panel_radius: Pixels,
    /// Основной размер шрифта.
    pub body: Pixels,
    /// Подписи.
    pub caption: Pixels,
    /// Заголовок раздела.
    pub heading: Pixels,
    /// Заголовок экрана.
    pub title: Pixels,
    /// Разрешить эффекты движения.
    pub animations: bool,
}
impl Global for Tokens {}

impl Tokens {
    // У поля ввода контур должен оставаться видимым и на поверхности,
    // и на фоне страницы. Тонкие разделители для этого слишком бледные.
    pub(crate) fn input_outline(self) -> Hsla {
        let c = self.colors;
        c.surface
            .blend(c.text.opacity(if self.dark { 0.37 } else { 0.52 }))
    }

    /// Готовит параметры для окна или предпросмотра.
    pub fn resolve(theme: Theme, dark: bool) -> Self {
        let body = f32::from(theme.font_size.clamp(12, 20));
        let gap = match theme.density {
            Density::Compact => 6.,
            Density::Normal => 8.,
            Density::Comfortable => 10.,
        };
        Self {
            colors: Colors::resolve(theme, dark),
            dark,
            control: px(body + 3. + gap * 2.),
            gap: px(gap),
            padding: px(2. * gap),
            radius: px(7.),
            panel_radius: px(11.),
            body: px(body),
            caption: px((body - 2.).max(11.)),
            heading: px(body + 2.),
            title: px(body + 10.),
            animations: theme.animations,
        }
    }
}

/// Текущие параметры после инициализации TNEngine.
pub fn tokens(cx: &App) -> Tokens {
    let mut t = *cx.global::<Tokens>();
    // В Linux портальная настройка движения может прийти уже после открытия окна.
    t.animations &= !cx.reduce_motion();
    t
}

/// Применяет тему к глобальным компонентам и обновляет все окна.
pub fn apply_theme(theme: Theme, window: &mut Window, cx: &mut App) {
    let mode = match theme.mode {
        ThemeMode::System => ComponentMode::from(window.appearance()),
        ThemeMode::Light => ComponentMode::Light,
        ThemeMode::Dark => ComponentMode::Dark,
    };
    let t = Tokens::resolve(theme, mode.is_dark());
    let c = t.colors;
    cx.set_global(t);
    ComponentTheme::change(mode, Some(window), cx);
    let fonts = cx.text_system().all_font_names();
    let ui_font = ["Inter", "Noto Sans"]
        .into_iter()
        .find(|font| fonts.iter().any(|name| name == font));
    ComponentTheme::update(cx, |base| {
        if let Some(name) = ui_font {
            base.font_family = name.into();
        }
        base.radius = t.radius;
        base.radius_lg = t.panel_radius;
        base.font_size = t.body;
        // В окне шириной 375 px по краям уведомления остаётся по 16 px.
        base.notification.width = px(343.);
        base.motion = Default::default();
        if !t.animations {
            base.motion.duration_fast = Duration::ZERO;
            base.motion.duration_normal = Duration::ZERO;
            base.motion.duration_slow = Duration::ZERO;
            // Switch и Slider сами выбирают режим перемещения бегунка.
            // Нулевая длительность пружины сохраняет мгновенный отклик при любом режиме.
            base.motion.spring_move = Spring::new(Duration::ZERO);
            base.motion.spring_control = Spring::new(Duration::ZERO);
        }
        let v = &mut base.colors;
        v.background = c.background;
        v.foreground = c.text;
        v.border = c.border;
        v.muted = c.control;
        v.muted_foreground = c.muted;
        v.input = c.border.blend(c.text.opacity(0.08));
        v.primary = c.accent;
        v.primary_foreground = c.on_accent;
        v.primary_hover = c.accent.blend(c.text.opacity(0.12));
        v.primary_active = c.accent.blend(c.on_accent.opacity(0.10));
        v.button_primary = v.primary;
        v.button_primary_foreground = v.primary_foreground;
        v.button_primary_hover = v.primary_hover;
        v.button_primary_active = v.primary_active;
        v.button = c.control;
        v.button_foreground = c.text;
        v.button_hover = c.hover;
        v.button_active = c.border;
        // Field, Alert и уведомления используют те же цвета, что и экран приложения.
        v.warning = c.warning;
        v.warning_foreground = c.on_accent;
        v.success = c.success;
        v.success_foreground = c.on_accent;
        v.danger = c.danger;
        v.danger_foreground = c.on_accent;
        v.button_danger = c.danger;
        v.button_danger_foreground = c.on_accent;
        v.button_danger_hover = c.danger.blend(c.text.opacity(0.1));
        v.button_danger_active = c.danger.blend(c.on_accent.opacity(0.08));
        v.accent = c.hover;
        v.accent_foreground = c.text;
        v.ring = c.accent;
        v.caret = c.accent;
        v.selection = c.accent.opacity(0.3);
        v.popover = c.surface;
        v.popover_foreground = c.text;
        v.sidebar = c.sidebar;
        v.sidebar_foreground = c.text;
        v.sidebar_border = c.border;
        v.sidebar_accent = c.selected;
        v.sidebar_accent_foreground = c.accent;
        v.group_box = c.surface;
        v.group_box_foreground = c.text;
        v.list = c.surface;
        v.list_hover = c.hover;
        v.list_active = c.selected;
        v.list_active_border = c.accent;
        v.list_highlight_foreground = c.accent;
        v.progress_bar = c.accent;
        v.link = c.accent;
        v.tab_active_foreground = c.accent;
        v.switch = c.switch_track();
        v.switch_thumb = c.on_accent;
        v.slider_bar = c.accent;
        v.skeleton = c.control;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn luminance(c: Hsla) -> f32 {
        let c = c.to_rgb();
        let lin = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }
    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let a = luminance(a);
        let b = luminance(b);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn text_remains_legible_for_all_presets() {
        for palette in PALETTES {
            for accent in [
                Accent::Blue,
                Accent::Green,
                Accent::Teal,
                Accent::Rose,
                Accent::Amber,
                Accent::Violet,
            ] {
                for dark in [false, true] {
                    let t = Tokens::resolve(Theme::new().palette(palette).accent(accent), dark);
                    let c = t.colors;
                    for bg in [c.background, c.surface, c.sidebar, c.control, c.hover] {
                        for fg in [c.text, c.muted, c.accent, c.success, c.warning, c.danger] {
                            assert!(
                                contrast(bg, fg) >= 4.5,
                                "{palette:?}, {accent:?}, {dark}, {bg:?}, {fg:?}"
                            );
                        }
                    }
                    for bg in [c.background, c.surface] {
                        for outline in [t.input_outline(), c.switch_track(), c.selection_outline()]
                        {
                            assert!(
                                contrast(bg, outline) >= 3.,
                                "{palette:?}, {accent:?}, {dark}, {bg:?}, {outline:?}"
                            );
                        }
                    }
                    assert!(contrast(c.switch_track(), c.on_accent) >= 3.);
                    assert!(contrast(c.selection_outline(), c.selected) >= 3.);
                    assert!(contrast(c.danger, c.on_accent) >= 4.5);
                    assert!(contrast(c.accent, c.on_accent) >= 4.5);
                    assert!(
                        contrast(c.selected, c.accent) >= 4.5,
                        "{palette:?}, {accent:?}, {dark}"
                    );
                }
            }
        }
    }
    #[test]
    fn density_changes_controls_without_scaling_text() {
        let [a, b, c] = [Density::Compact, Density::Normal, Density::Comfortable].map(|density| {
            Tokens::resolve(
                Theme {
                    density,
                    ..Default::default()
                },
                false,
            )
        });
        assert!(a.control < b.control && b.control < c.control);
        assert_eq!(a.body, c.body);
    }
}
