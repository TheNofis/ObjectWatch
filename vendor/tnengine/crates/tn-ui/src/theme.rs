//! Разрешение темы в цвета и размеры и их передача в gpui-component.
use gpui::{
    App, Background, BoxShadow, Global, Hsla, Pixels, Task, Window, black, linear_color_stop,
    linear_gradient, px, rgb,
};
use gpui_base::Spring;
use gpui_component::{ActiveTheme, Theme as ComponentTheme, ThemeMode as ComponentMode};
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    /// Фон окна в левом верхнем углу.
    pub background: Hsla,
    /// Фон окна в правом нижнем углу. Между двумя цветами идёт плавный переход.
    pub horizon: Hsla,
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
    /// Акцент для текста, значков и фокуса.
    pub accent: Hsla,
    /// Акцентная заливка кнопок и выбранного раздела.
    pub fill: Hsla,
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

/// Акцент для текста и значков. Для заливок есть [`accent_fill`].
pub fn accent_color(accent: Accent, dark: bool) -> Hsla {
    let (light, night) = match accent {
        Accent::Blue => (0x2455d1, 0x86aeff),
        Accent::Amber => (0x8a4a00, 0xf7b93e),
        Accent::Green => (0x0b6a3b, 0x62d394),
        Accent::Violet => (0x673ed0, 0xb29bff),
        Accent::Rose => (0xb51f5e, 0xff8db3),
        Accent::Teal => (0x00666b, 0x4fd6cb),
        Accent::Coral => (0xb83409, 0xff8a63),
    };
    rgb(if dark { night } else { light }).into()
}

/// Яркая заливка акцента для кнопок, меток выбора и образцов цвета.
pub fn accent_fill(accent: Accent, dark: bool) -> Hsla {
    if dark {
        return accent_color(accent, true);
    }
    rgb(match accent {
        Accent::Blue => 0x2f68f2,
        Accent::Amber => 0xa85a00,
        Accent::Green => 0x0a7f47,
        Accent::Violet => 0x7a4df0,
        Accent::Rose => 0xd02a70,
        Accent::Teal => 0x007c83,
        Accent::Coral => 0xd53f0d,
    })
    .into()
}

impl Colors {
    /// Фон окна с плавным переходом от `background` к `horizon`.
    pub fn backdrop(self) -> Background {
        linear_gradient(
            160.,
            linear_color_stop(self.background, 0.),
            linear_color_stop(self.horizon, 1.),
        )
    }

    fn mix(self, to: Self, progress: f32) -> Self {
        let mix = |a: Hsla, b: Hsla| a.blend(b.opacity(progress));
        // При смене яркости текст и фон встретились бы в одном сером цвете.
        // Поэтому текст и знаки переключаются сразу, когда фон становится средне-серым.
        let flip = (self.text.l - to.text.l).abs() > 0.5;
        let turn = if to.text.l > self.text.l { 0.55 } else { 0.45 };
        let ink = |a: Hsla, b: Hsla| match flip {
            false => mix(a, b),
            true if progress < turn => a,
            true => b,
        };
        Self {
            background: mix(self.background, to.background),
            horizon: mix(self.horizon, to.horizon),
            surface: mix(self.surface, to.surface),
            sidebar: mix(self.sidebar, to.sidebar),
            control: mix(self.control, to.control),
            hover: mix(self.hover, to.hover),
            border: mix(self.border, to.border),
            text: ink(self.text, to.text),
            muted: ink(self.muted, to.muted),
            accent: ink(self.accent, to.accent),
            fill: ink(self.fill, to.fill),
            on_accent: ink(self.on_accent, to.on_accent),
            selected: mix(self.selected, to.selected),
            success: ink(self.success, to.success),
            warning: ink(self.warning, to.warning),
            danger: ink(self.danger, to.danger),
        }
    }

    fn switch_track(self) -> Hsla {
        self.surface.blend(self.text.opacity(0.58))
    }

    /// Вычисляет палитру без создания окна.
    pub fn resolve(theme: Theme, dark: bool) -> Self {
        let [bg, horizon, surface, sidebar, ink, muted] = match (theme.palette, dark) {
            (Palette::Graphite, true) => {
                [0x17181c, 0x24212a, 0x26272d, 0x1b1c21, 0xf4f5f7, 0xaeb0ba]
            }
            (Palette::Graphite, false) => {
                [0xe9ebf0, 0xf5f1f3, 0xffffff, 0xf4f4f6, 0x1b1c22, 0x565863]
            }
            (Palette::Slate, true) => [0x16202f, 0x2a2033, 0x222a37, 0x1a222e, 0xf0f3f8, 0xa9b3c3],
            (Palette::Slate, false) => [0xdfe8f6, 0xf6ebe6, 0xffffff, 0xf1f4f9, 0x1a2230, 0x525c6d],
            (Palette::Midnight, true) => {
                [0x12163a, 0x2a1636, 0x20244a, 0x171b3d, 0xf1f2ff, 0xb0b5dc]
            }
            (Palette::Midnight, false) => {
                [0xe0e2fb, 0xf5e6f4, 0xffffff, 0xf2f2fd, 0x191b3c, 0x53577c]
            }
            (Palette::Warm, true) => [0x231c16, 0x2c1a1f, 0x2f2822, 0x28211b, 0xfaf5ee, 0xbfb4a6],
            (Palette::Warm, false) => [0xf3ead9, 0xf8e4dd, 0xffffff, 0xfaf5ec, 0x29221b, 0x60554a],
        };
        let background = Hsla::from(rgb(bg));
        let surface = Hsla::from(rgb(surface));
        let text = Hsla::from(rgb(ink));
        let accent = accent_color(theme.accent, dark);
        let shade = |a| surface.blend(text.opacity(a));
        Self {
            background,
            horizon: rgb(horizon).into(),
            surface,
            sidebar: rgb(sidebar).into(),
            text,
            muted: rgb(muted).into(),
            control: shade(0.055),
            hover: shade(0.09),
            border: shade(0.12),
            accent,
            fill: accent_fill(theme.accent, dark),
            on_accent: rgb(if dark { 0x10141b } else { 0xffffff }).into(),
            selected: surface.blend(accent.opacity(if dark { 0.14 } else { 0.10 })),
            success: accent_color(Accent::Green, dark),
            warning: accent_color(Accent::Amber, dark),
            danger: rgb(if dark { 0xff9a9a } else { 0xb01f2e }).into(),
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
    /// Скругление полей, пунктов меню и всплывающих окон. Кнопки скруглены полностью.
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
    /// Мягкая тень поверхности, которая лежит над фоном окна.
    pub fn shadow(self) -> Vec<BoxShadow> {
        let (ink, wide, near) = if self.dark {
            (black(), 0.5, 0.2)
        } else {
            (Hsla::from(rgb(0x24365a)), 0.2, 0.05)
        };
        let mut shadow = vec![
            BoxShadow::new(px(0.), px(16.), ink.opacity(wide))
                .blur_radius(px(30.))
                .spread_radius(px(-16.)),
            BoxShadow::new(px(0.), px(2.), ink.opacity(near)).blur_radius(px(8.)),
        ];
        if self.dark {
            // На тёмном тень почти не видна. Край поверхности держит тонкий контур.
            let edge = self.colors.text.opacity(0.07);
            shadow.push(BoxShadow::new(px(0.), px(0.), edge).spread_radius(px(1.)));
        }
        shadow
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
            control: px(body + 7. + gap * 2.),
            gap: px(gap),
            padding: px(2.5 * gap),
            radius: px(16.),
            panel_radius: px(26.),
            body: px(body),
            caption: px((body - 2.).max(11.)),
            heading: px(body + 2.),
            title: px(body + 13.),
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

// Замена задачи отменяет предыдущий переход.
struct Fade(#[expect(dead_code, reason = "Владеет задачей перехода")] Task<()>);
impl Global for Fade {}

/// Применяет тему к глобальным компонентам и обновляет все окна.
///
/// Размеры и режим меняются сразу. Цвета плавно переходят от показанных на
/// экране, если анимации включены.
pub fn apply_theme(theme: Theme, window: &mut Window, cx: &mut App) {
    let mode = match theme.mode {
        ThemeMode::System => ComponentMode::from(window.appearance()),
        ThemeMode::Light => ComponentMode::Light,
        ThemeMode::Dark => ComponentMode::Dark,
    };
    let t = Tokens::resolve(theme, mode.is_dark());
    let shown = cx.try_global::<Tokens>().map(|t| t.colors);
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
    });
    let animated = tokens(cx).animations;
    let fade = match shown.filter(|from| animated && *from != t.colors) {
        Some(from) => fade(from, t.colors, cx),
        None => {
            show(t.colors, cx);
            Task::ready(())
        }
    };
    cx.set_global(Fade(fade));
}

fn fade(from: Colors, to: Colors, cx: &mut App) -> Task<()> {
    show(from, cx);
    let duration = cx.theme().motion.duration_normal;
    let started = cx.background_executor().now();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(8))
                .await;
            let done = cx.update(|cx| {
                let elapsed = cx.background_executor().now() - started;
                let progress = elapsed.as_secs_f32() / duration.as_secs_f32();
                let done = progress >= 1.;
                show(if done { to } else { from.mix(to, progress) }, cx);
                done
            });
            if done {
                break;
            }
        }
    })
}

/// Передаёт цвета элементам TNEngine и gpui-component.
fn show(c: Colors, cx: &mut App) {
    cx.global_mut::<Tokens>().colors = c;
    ComponentTheme::update(cx, |base| {
        let v = &mut base.colors;
        // Здесь это фон диалогов и недоступных кнопок. Окно заливает `layout::page`.
        v.background = c.surface;
        v.foreground = c.text;
        v.border = c.border;
        v.muted = c.control;
        v.muted_foreground = c.muted;
        v.input = c.control;
        v.primary = c.fill;
        v.primary_foreground = c.on_accent;
        v.primary_hover = c.fill.blend(c.text.opacity(0.12));
        v.primary_active = c.fill.blend(c.text.opacity(0.2));
        v.button_primary = v.primary;
        v.button_primary_foreground = v.primary_foreground;
        v.button_primary_hover = v.primary_hover;
        v.button_primary_active = v.primary_active;
        v.button = c.control;
        v.button_foreground = c.text;
        v.secondary = c.control;
        v.secondary_foreground = c.text;
        v.button_secondary = c.control;
        v.button_hover = c.hover;
        v.button_active = c.hover.blend(c.text.opacity(0.08));
        v.secondary_active = v.button_active;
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
        v.progress_bar = c.fill;
        v.link = c.accent;
        v.tab_active_foreground = c.accent;
        v.switch = c.switch_track();
        v.switch_thumb = c.on_accent;
        v.slider_bar = c.fill;
        v.skeleton = c.control;
    });
    cx.refresh_windows();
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
                Accent::Coral,
            ] {
                for dark in [false, true] {
                    let t = Tokens::resolve(Theme::new().palette(palette).accent(accent), dark);
                    let c = t.colors;
                    for bg in [
                        c.background,
                        c.horizon,
                        c.surface,
                        c.sidebar,
                        c.control,
                        c.hover,
                    ] {
                        for fg in [c.text, c.muted, c.accent, c.success, c.warning, c.danger] {
                            assert!(
                                contrast(bg, fg) >= 4.5,
                                "{palette:?}, {accent:?}, {dark}, {bg:?}, {fg:?}"
                            );
                        }
                    }
                    for bg in [c.background, c.horizon, c.surface] {
                        assert!(contrast(bg, c.switch_track()) >= 3.);
                    }
                    assert!(contrast(c.switch_track(), c.on_accent) >= 3.);
                    // Надпись на выбранном варианте и подсказке.
                    assert!(contrast(c.text, c.surface) >= 4.5);
                    assert!(contrast(c.danger, c.on_accent) >= 4.5);
                    assert!(contrast(c.accent, c.on_accent) >= 4.5);
                    assert!(contrast(c.fill, c.on_accent) >= 4.5);
                    assert!(
                        contrast(c.selected, c.accent) >= 4.5,
                        "{palette:?}, {accent:?}, {dark}"
                    );
                }
            }
        }
    }
    #[test]
    fn text_stays_visible_while_the_theme_fades() {
        for palette in PALETTES {
            let [dark, light] =
                [true, false].map(|dark| Colors::resolve(Theme::new().palette(palette), dark));
            for (from, to) in [(dark, light), (light, dark)] {
                for step in 0..=20 {
                    let c = from.mix(to, step as f32 / 20.);
                    for bg in [c.background, c.horizon, c.surface, c.sidebar] {
                        assert!(contrast(bg, c.text) >= 3., "{palette:?}, {step}");
                    }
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
