//! Разделы настроек можно размещать вместе или по отдельности.
use crate::{SaveState, Session, persistence, preferences};
use gpui::{App, Div, Role, SharedString, Window, div, prelude::*, px};
use gpui_component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, button::ButtonVariants};
use gpui_kit_assets::IconName;
use tn_core::{Accent, Density, Preferences, ThemeMode};
use tn_ui::{
    self as ui, Translations,
    theme::{PALETTES, accent_fill, apply_theme, palette_name},
    tokens, tr,
};

/// Сразу применяет настройки и передаёт последний снимок в очередь записи.
/// При ошибке изменения остаются в памяти, а пользователь видит уведомление.
/// Повтор того же изменения после ошибки заново запускает запись.
pub fn update_preferences(
    window: &mut Window,
    cx: &mut App,
    change: impl FnOnce(&mut Preferences),
) {
    let previous = preferences(cx).clone();
    let mut next = previous.clone();
    change(&mut next);
    next.normalize();
    if next == previous && cx.global::<Session>().save_state() != SaveState::Failed {
        return;
    }
    let language_changed = next.language != previous.language;
    let theme_changed = next.theme != previous.theme;
    cx.global_mut::<Session>().preferences = next;
    if language_changed {
        let language = preferences(cx).language.clone();
        let catalog = &mut cx.global_mut::<Translations>().0;
        catalog.select(language.as_deref());
        gpui_component::set_locale(catalog.language());
    }
    if theme_changed {
        apply_theme(preferences(cx).theme, window, cx);
    } else {
        cx.refresh_windows();
    }
    persistence::save(window, cx);
}

/// Повторяет неудавшуюся запись без изменения текущих значений.
pub fn retry_save(window: &mut Window, cx: &mut App) {
    if cx.global::<Session>().save_state() == SaveState::Failed {
        update_preferences(window, cx, |_| {});
    }
}

/// Вернуть настройки, заданные при создании `Application`.
pub fn reset_preferences(w: &mut Window, cx: &mut App) {
    let defaults = cx.global::<Session>().defaults().clone();
    update_preferences(w, cx, move |prefs| *prefs = defaults);
}

fn choices<T: Clone + PartialEq + 'static>(
    id: &'static str,
    current: T,
    options: impl IntoIterator<Item = (T, SharedString)>,
    set: fn(&mut Preferences, T),
    cx: &App,
) -> Div {
    let t = tokens(cx);
    let buttons = options
        .into_iter()
        .enumerate()
        .map(|(index, (value, label))| {
            ui::button((id, index), label, cx)
                .px(px(6.))
                .min_w(t.control * 1.5)
                .flex_grow(1.)
                .selected(current == value)
                .on_click(move |_, w, cx| update_preferences(w, cx, |p| set(p, value.clone())))
        });
    let label = tr(cx, id);
    let group = ui::choice_group(id, label.clone(), buttons, cx).w(t.body * 21.);
    ui::setting_row(label, group, cx)
}

/// Выбор яркости с реакцией на изменения системной темы.
pub fn mode_picker(cx: &App) -> Div {
    choices(
        "tn-mode",
        preferences(cx).theme.mode,
        [
            (ThemeMode::System, tr(cx, "tn-system")),
            (ThemeMode::Light, tr(cx, "tn-light")),
            (ThemeMode::Dark, tr(cx, "tn-dark")),
        ],
        |p, v| p.theme.mode = v,
        cx,
    )
}

/// Палитра поверхностей, независимо от яркости и акцента.
pub fn palette_picker(cx: &App) -> Div {
    let t = tokens(cx);
    let current = preferences(cx).theme.palette;
    let buttons = PALETTES.map(|palette| {
        let label = palette_name(palette);
        ui::button(label, label, cx)
            .px(px(4.))
            .min_w(t.body * 4.5)
            .selected(palette == current)
            .on_click(move |_, w, cx| update_preferences(w, cx, |p| p.theme.palette = palette))
    });
    let label = tr(cx, "tn-palette");
    let group = ui::choice_pairs("tn-palette", label.clone(), buttons, cx).w(t.body * 21.);
    ui::setting_row(label, group, cx)
}

/// Выбор акцента с текстовой подсказкой и отметкой текущего цвета.
pub fn accent_picker(cx: &App) -> Div {
    let t = tokens(cx);
    let side = t.control - px(6.);
    let buttons = [
        (Accent::Coral, "tn-coral"),
        (Accent::Blue, "tn-blue"),
        (Accent::Amber, "tn-amber"),
        (Accent::Green, "tn-green"),
        (Accent::Violet, "tn-violet"),
        (Accent::Rose, "tn-rose"),
        (Accent::Teal, "tn-teal"),
    ]
    .into_iter()
    .map(|(accent, key)| {
        let selected = preferences(cx).theme.accent == accent;
        let label = tr(cx, key);
        let sample = div()
            .flex()
            .size(side - px(8.))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(accent_fill(accent, t.dark))
            .when(selected, |s| {
                s.child(
                    Icon::new(IconName::Check)
                        .small()
                        .text_color(t.colors.on_accent),
                )
            });
        gpui_component::button::Button::new(key)
            .ghost()
            .size(side)
            .rounded(side)
            .border_2()
            .border_color(accent_fill(accent, t.dark).opacity(if selected { 1. } else { 0. }))
            .px_0()
            .tab_stop(true)
            .toggled(selected)
            .accessibility_label(label.clone())
            .tooltip(label)
            .child(sample)
            .on_click(move |_, w, cx| update_preferences(w, cx, |p| p.theme.accent = accent))
    });
    // В узком окне сжимаем промежутки до компактных 6 px, сохраняя
    // размер каждой кнопки и обычный отступ при достаточной ширине.
    let count = buttons.len() as f32;
    let colors = ui::Toolbar::new("tn-accent")
        .aria_label(tr(cx, "tn-accent"))
        .flex()
        .items_center()
        .gap_y(t.gap)
        .w(side * count + t.gap * (count - 1.))
        .max_w_full()
        .min_w_0()
        .gap_x(px(6.))
        .justify_between()
        .flex_wrap()
        .children(buttons);
    ui::setting_row(tr(cx, "tn-accent"), colors, cx)
}

/// Языки из подключённых каталогов. Дополнительные языки обозначаются тегом.
pub fn language_picker(cx: &App) -> Div {
    let catalog = &cx.global::<Translations>().0;
    let options =
        std::iter::once((None, tr(cx, "tn-system"))).chain(catalog.languages().map(|lang| {
            let label = match lang {
                "en" => "English",
                "ru" => "Русский",
                _ => lang,
            };
            (Some(lang.to_owned()), label.to_owned().into())
        }));
    choices(
        "tn-language",
        preferences(cx).language.clone(),
        options,
        |p, v| p.language = v,
        cx,
    )
}

/// Все параметры внешнего вида в одной группе.
pub fn appearance(cx: &App) -> Div {
    appearance_rows(cx, &|_, row| row)
}

fn appearance_rows(cx: &App, row: &impl Fn(&'static str, Div) -> Div) -> Div {
    let t = tokens(cx);
    let current = preferences(cx).theme;
    let density = choices(
        "tn-density",
        current.density,
        [
            (Density::Compact, tr(cx, "tn-compact")),
            (Density::Normal, tr(cx, "tn-normal")),
            (Density::Comfortable, tr(cx, "tn-comfortable")),
        ],
        |p, v| p.theme.density = v,
        cx,
    );
    let font = ui::row(cx)
        .gap_0()
        .p(px(4.))
        .rounded(t.control)
        .bg(t.colors.control)
        .child(
            ui::icon_button("tn-smaller", IconName::Minus, tr(cx, "tn-smaller"), cx)
                .disabled(current.font_size <= 12)
                .on_click(|_, w, cx| update_preferences(w, cx, |p| p.theme.font_size -= 1)),
        )
        .child(
            div()
                .w(t.body * 4.)
                .text_center()
                .font_family(cx.theme().mono_font_family.clone())
                .child(format!("{} px", current.font_size))
                .child(ui::announcement(
                    "tn-size-value",
                    format!("{} · {} px", tr(cx, "tn-text-size"), current.font_size),
                )),
        )
        .child(
            ui::icon_button("tn-larger", IconName::Plus, tr(cx, "tn-larger"), cx)
                .disabled(current.font_size >= 20)
                .on_click(|_, w, cx| update_preferences(w, cx, |p| p.theme.font_size += 1)),
        );
    let animations = ui::toggle_row(
        "tn-animations",
        tr(cx, "tn-animations"),
        current.animations,
        |value, w, cx| update_preferences(w, cx, |p| p.theme.animations = *value),
        cx,
    );
    ui::column(cx)
        .gap_0()
        .child(ui::heading(tr(cx, "tn-appearance"), cx))
        .child(row("tn-mode", mode_picker(cx)))
        .child(row("tn-palette", palette_picker(cx)))
        .child(row("tn-accent", accent_picker(cx)))
        .child(ui::divider(cx).my(t.gap))
        .child(row("tn-density", density))
        .child(row(
            "tn-text-size",
            ui::setting_row(tr(cx, "tn-text-size"), font, cx),
        ))
        .child(row("tn-animations", animations))
}

/// Прикладной переключатель с автоматическим сохранением. По умолчанию выключен.
pub fn switch_row(key: &'static str, label: impl Into<SharedString>, cx: &App) -> Div {
    let checked = preferences(cx)
        .switches
        .get(key)
        .copied()
        .unwrap_or_default();
    ui::toggle_row(
        key,
        label,
        checked,
        move |value, w, cx| {
            update_preferences(w, cx, |p| {
                p.switches.insert(key.to_owned(), *value);
            })
        },
        cx,
    )
}

fn save_notice(notice: persistence::Notice, pending: bool, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    let message = notice.message(cx);
    let failed = notice == persistence::Notice::Failed;
    let (icon, color) = if failed {
        (IconName::CircleAlert, t.colors.danger)
    } else {
        (IconName::TriangleAlert, t.colors.warning)
    };
    ui::row(cx)
        // Если пользователь видит всё сообщение и действие, отдельный тост
        // закрыл бы их в маленьком окне. При прокрутке мимо блока он нужен.
        .on_children_prepainted(move |children, w, cx| {
            let visible = w.content_mask().bounds;
            if cx.global::<Session>().notice_window == Some(w.window_handle())
                && children
                    .iter()
                    .all(|bounds| bounds.is_contained_within(&visible))
            {
                w.defer(cx, move |w, cx| notice.dismiss_duplicate(w, cx));
            }
        })
        .id("tn-settings-notice")
        .role(Role::Alert)
        .aria_label(message.clone())
        .w_full()
        .flex_wrap()
        .rounded(t.panel_radius)
        .border_1()
        .border_color(color.opacity(0.35))
        .bg(color.opacity(0.06))
        .p(t.gap)
        .child(
            ui::row(cx)
                .flex_basis(t.body * 20.)
                .flex_grow_1()
                .items_start()
                .min_w_0()
                .child(Icon::new(icon).mt(t.body * 0.3).text_color(color))
                .child(div().flex_1().min_w_0().child(message)),
        )
        .when(failed, |s| {
            s.child(
                ui::button("tn-retry-save", tr(cx, "tn-retry-save"), cx)
                    .icon(IconName::RotateCcw)
                    .loading(pending)
                    .on_click(|_, w, cx| retry_save(w, cx)),
            )
        })
}

/// Содержимое страницы. Передайте собственные группы через `extra`.
/// Владелец страницы выбирает заголовок и контейнер прокрутки.
pub fn page(cx: &App, extra: impl IntoElement) -> Div {
    page_with_rows(cx, extra, |_, row| row)
}

/// Стандартная страница с настройкой строк для переходов из поиска.
///
/// Обработчик получает ключ подписи и готовую строку. Ключи `tn-mode`,
/// `tn-palette`, `tn-accent`, `tn-density`, `tn-text-size`, `tn-animations`,
/// `tn-language` и `tn-about` одинаковы во всех локалях. В последней строке
/// находится и кнопка сброса. Прикладными элементами `extra` управляет экран.
/// Для перехода к строке привяжите к ней `track_focus` с `tab_stop(false)`,
/// затем на следующем кадре вызовите `window.focus_next(cx)`.
pub fn page_with_rows(
    cx: &App,
    extra: impl IntoElement,
    row: impl Fn(&'static str, Div) -> Div,
) -> Div {
    let session = cx.global::<Session>();
    let info = &session.info;
    let about = ui::column(cx)
        .max_w_full()
        .gap_0()
        .child(ui::heading(tr(cx, "tn-about"), cx))
        .child(
            ui::row(cx)
                .flex_wrap()
                .gap_y_0()
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .child(format!("{} {}", info.name, info.version)),
                )
                .child(ui::caption(
                    format!("TNEngine {}", env!("CARGO_PKG_VERSION")),
                    cx,
                )),
        );
    let reset = ui::button("tn-reset", tr(cx, "tn-reset"), cx)
        .icon(IconName::RotateCcw)
        .on_click(|_, w, cx| {
            ui::confirm_with(
                tr(cx, "tn-reset-question"),
                Some(tr(cx, "tn-reset-detail")),
                |cx| ui::button("reset", tr(cx, "tn-reset-action"), cx).danger(),
                w,
                cx,
                reset_preferences,
            )
        });
    let body = ui::column(cx)
        .w_full()
        .when_some(session.notice, |s, notice| {
            s.child(save_notice(
                notice,
                session.save_state() == SaveState::Pending,
                cx,
            ))
        })
        .child(appearance_rows(cx, &row))
        .child(ui::divider(cx))
        .child(row("tn-language", language_picker(cx)))
        .child(extra);
    #[cfg(feature = "updates")]
    let body = body.children(crate::updates::section(cx));
    body.child(ui::divider(cx)).child(row(
        "tn-about",
        ui::row(cx)
            .flex_wrap()
            .justify_between()
            .child(about)
            .child(reset),
    ))
}

/// Страница без дополнительных групп.
pub fn standard_page(cx: &App) -> Div {
    page(cx, div().hidden())
}
