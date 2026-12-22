//! Компоновки собираются из обычных элементов GPUI.
use gpui::{App, Div, ElementId, IntoElement, Pixels, SharedString, div, prelude::*, px};
use gpui_component::{
    Icon, Selectable,
    button::{Button, ButtonVariants},
};
use gpui_kit_assets::IconName;
use tn_ui::{column, tokens};

/// Рабочая область с фоном и шрифтом темы.
pub fn page(cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_w_0()
        .min_h_0()
        .bg(t.colors.background)
        .text_color(t.colors.text)
        .text_size(t.body)
}

/// Боковая панель с вертикальной навигацией.
pub fn sidebar(cx: &App) -> Div {
    let t = tokens(cx);
    column(cx)
        .h_full()
        .bg(t.colors.sidebar)
        .border_r_1()
        .border_color(t.colors.border)
        .p(t.padding)
}

/// Две панели. Левая сохраняет заданную ширину, правая заполняет остаток.
pub fn split(width: Pixels, left: impl IntoElement, right: impl IntoElement, cx: &App) -> Div {
    page(cx)
        .flex_row()
        .child(div().w(width).h_full().flex_shrink_0().child(left))
        .child(div().flex_1().min_w_0().h_full().child(right))
}

/// Строка боковой навигации. Выбор и смену экрана контролирует приложение.
pub fn nav_item(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> Button {
    nav_button(id.into(), icon, label.into(), selected, false, cx)
}

/// Компактный пункт меню с подписью для экранного диктора и всплывающей подсказкой.
/// Как и в [`nav_item`], метка слева указывает текущий раздел независимо от фокуса.
pub fn nav_icon(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> Button {
    nav_button(id.into(), icon, label.into(), selected, true, cx)
}

fn nav_button(
    id: ElementId,
    icon: IconName,
    label: SharedString,
    selected: bool,
    compact: bool,
    cx: &App,
) -> Button {
    let t = tokens(cx);
    let color = if selected {
        t.colors.accent
    } else {
        t.colors.text
    };
    let side = t.control.max(px(38.));
    let content = tn_ui::row(cx)
        .relative()
        .w_full()
        .gap(t.gap + px(3.))
        .text_color(color)
        .when(compact, |s| s.justify_center())
        .when(!compact, |s| s.px(px(10.)))
        .child(Icon::new(icon).size(t.body + px(2.)))
        .when(!compact, |s| {
            s.child(div().min_w_0().truncate().child(label.clone()))
        })
        .when(selected, |s| {
            s.child(
                div()
                    .absolute()
                    .left_0()
                    .h(t.body + px(4.))
                    .w(px(3.))
                    .rounded_full()
                    .bg(t.colors.accent),
            )
        });
    Button::new(id)
        .ghost()
        .border_1()
        .border_color(t.colors.border.opacity(0.))
        .px_0()
        .accessibility_label(label.clone())
        .selected(selected)
        .aria_selected(selected)
        .tab_stop(true)
        .when(compact, |s| s.w(side).h(side).tooltip(label))
        .when(!compact, |s| s.w_full().h(t.control + t.gap))
        .when(selected, |s| s.bg(t.colors.selected))
        .child(content)
}
