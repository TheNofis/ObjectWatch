//! Готовые элементы возвращают обычные типы GPUI и допускают дальнейшую настройку.
use crate::{tokens, tr};
use gpui::{
    App, Div, ElementId, Entity, FontWeight, Hsla, SharedString, Window, div, prelude::*, px,
};
use gpui_component::{
    Icon, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::{DialogEntrance, DialogFooter},
    input::{Input, InputState},
    live_region::LiveRegion,
    notification::Notification,
    spinner::Spinner,
    switch::Switch,
};
use gpui_kit_assets::IconName;
use std::rc::Rc;

/// Горизонтальная группа с отступами текущей плотности.
pub fn row(cx: &App) -> Div {
    div().flex().items_center().gap(tokens(cx).gap)
}

/// Вертикальная группа.
pub fn column(cx: &App) -> Div {
    div().flex().flex_col().gap(tokens(cx).gap)
}

/// Контейнер с фоном поверхности.
pub fn panel(cx: &App) -> Div {
    let t = tokens(cx);
    column(cx)
        .bg(t.colors.surface)
        .text_color(t.colors.text)
        .p(t.padding)
}

/// Самостоятельная группа, которая парит над фоном окна.
pub fn card(cx: &App) -> Div {
    raise(panel(cx), cx).rounded(tokens(cx).panel_radius)
}

/// Поднимает элемент над фоном окна: светлая поверхность и мягкая тень.
/// Подходит для групп выбора вне карточек. Внутри карточки тень не нужна.
pub fn raise<E: Styled>(element: E, cx: &App) -> E {
    let t = tokens(cx);
    element.bg(t.colors.surface).shadow(t.shadow())
}

/// Горизонтальный разделитель.
pub fn divider(cx: &App) -> Div {
    div()
        .w_full()
        .h(px(1.))
        .flex_shrink_0()
        .bg(tokens(cx).colors.border)
}

/// Заголовок страницы.
pub fn title(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .text_size(t.title)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.colors.text)
        .child(text.into())
}

/// Заголовок группы.
pub fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .text_size(t.heading)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.colors.text)
        .child(text.into())
}

/// Пояснение или подпись.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .text_size(t.caption)
        .text_color(t.colors.muted)
        .child(text.into())
}

/// Сообщает экранному диктору об изменении уже видимого текста без переноса
/// фокуса. Добавьте результат в дерево через `.child(...)` со стабильным
/// идентификатором. Пустая строка не вызывает объявления.
///
/// Для текста, который сам занимает место на экране, используйте
/// [`LiveRegion::new`]. Не озвучивайте частые промежуточные значения таймера.
pub fn announcement(id: impl Into<ElementId>, message: impl Into<SharedString>) -> LiveRegion {
    LiveRegion::new(id, message)
        .absolute()
        .size_0()
        .overflow_hidden()
}

/// Кнопка с текстом. Вариант и обработчик задаёт вызывающий код.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Button {
    let t = tokens(cx);
    Button::new(id)
        .label(label)
        .h(t.control)
        .px(t.padding * 0.8)
        .rounded(t.control)
        .font_weight(FontWeight::MEDIUM)
        .tab_stop(true)
}

/// Кнопка с пиктограммой, подсказкой и доступным именем.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    let t = tokens(cx);
    Button::new(id)
        .ghost()
        .icon(icon)
        .size(t.control)
        .rounded(t.control)
        .border_1()
        .border_color(t.colors.border.opacity(0.))
        .tab_stop(true)
        .accessibility_label(label.clone())
        .tooltip(label)
}

/// Поле с внешним состоянием. Одна сущность на всё время жизни поля.
pub fn input(state: &Entity<InputState>, cx: &App) -> Input {
    let t = tokens(cx);
    Input::new(state)
        .h(t.control)
        .min_h(t.control)
        .px(t.padding * 0.6)
        .bg(t.colors.control)
}

/// Поиск с очисткой. Запрос и фильтрация принадлежат экрану.
pub fn search(state: &Entity<InputState>, cx: &App) -> Input {
    input(state, cx)
        .prefix(
            Icon::new(IconName::Search)
                .small()
                .text_color(tokens(cx).colors.muted),
        )
        .cleanable(true)
}

/// Группа подписи и произвольного элемента ввода.
pub fn field(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    column(cx).child(label.into()).child(control)
}

/// Строка настроек с переносом управления при недостатке ширины.
pub fn setting_row(label: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    let t = tokens(cx);
    row(cx)
        .w_full()
        .justify_between()
        .flex_wrap()
        .py(t.gap * 0.75)
        .child(
            div()
                .max_w_full()
                .min_w(t.body * 5.)
                .flex_shrink_0()
                .child(label.into()),
        )
        .child(control)
}

/// Переключатель, который можно встроить в строку с внешней подписью.
pub fn toggle(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Switch {
    Switch::new(id).accessibility_label(label).checked(checked)
}

/// Строка переключателя с кликабельной подписью и одной остановкой Tab.
///
/// Переключатель остаётся у правого края при переносе длинного текста.
/// Владелец состояния применяет новое значение и запрашивает перерисовку.
pub fn toggle_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let id = id.into();
    let label = label.into();
    let t = tokens(cx);
    let on_change = Rc::new(on_change);
    let on_label = on_change.clone();
    row(cx)
        .w_full()
        .child(
            row(cx)
                .id((id.clone(), "label"))
                .min_h(t.control)
                .min_w_0()
                .flex_1()
                .cursor_pointer()
                .hover(|s| s.text_color(t.colors.accent))
                .child(div().min_w_0().child(label.clone()))
                .on_click(move |_, w, cx| on_label(&!checked, w, cx)),
        )
        .child(toggle(id, label, checked).on_change(move |value, w, cx| on_change(value, w, cx)))
}

/// Круглая подложка для значка в тон его цвета. Выделяет сообщение,
/// пустое состояние или строку списка.
pub fn badge(mark: impl IntoElement, color: Hsla, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .size(tokens(cx).control * 1.35)
        .rounded_full()
        .bg(color.opacity(0.12))
        .text_color(color)
        .child(mark)
}

/// Состояние пустой выборки или сбоя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Пустой результат.
    Empty,
    /// Ошибка операции.
    Error,
    /// Идёт загрузка.
    Loading,
}

/// Состояние области с пояснением. Действие повтора можно добавить через `.child(...)`.
/// В цикле назначьте каждой области собственный `.id(...)`.
#[track_caller]
pub fn state_view(state: State, detail: impl Into<SharedString>, cx: &App) -> Div {
    let t = tokens(cx);
    let (key, icon, color) = match state {
        State::Empty => ("tn-no-results", IconName::Inbox, t.colors.muted),
        State::Error => ("tn-error", IconName::TriangleAlert, t.colors.danger),
        State::Loading => ("tn-loading", IconName::Hourglass, t.colors.accent),
    };
    let mark = if state == State::Loading && t.animations {
        Spinner::new().large().color(color).into_any_element()
    } else {
        Icon::new(icon).large().text_color(color).into_any_element()
    };
    let mark = badge(mark, color, cx);
    let title = tr(cx, key);
    let detail = detail.into();
    column(cx)
        .p(t.padding)
        .items_center()
        .justify_center()
        .child(mark)
        .child(announcement(
            std::panic::Location::caller(),
            format!("{title}\n{detail}"),
        ))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(caption(detail, cx).text_center())
}

struct Message;

/// Краткое сообщение о результате действия. Следующий вызов в том же окне
/// заменяет предыдущее сообщение. Для независимых уведомлений со своими
/// действиями используйте `WindowExt::push_notification`.
pub fn notify(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let message = message.into();
    let note = Notification::info(message.clone())
        .id::<Message>()
        .content(move |_, _, _| announcement("tn-message", message.clone()).into_any_element());
    window.push_notification(note, cx);
}

/// Убирает сообщение [`notify`] перед открытием диалога. Другие уведомления
/// окна, включая предупреждения о записи настроек, остаются на месте.
pub fn dismiss_message(window: &mut Window, cx: &mut App) {
    window.remove_notification::<Message>(cx);
}

/// Запрашивает подтверждение. Обработчик вызывается только при положительном ответе.
pub fn confirm(
    question: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    accepted: impl Fn(&mut Window, &mut App) + 'static,
) {
    confirm_with(
        question,
        None,
        |cx| button("confirm", tr(cx, "tn-confirm"), cx).primary(),
        window,
        cx,
        accepted,
    );
}

/// Подтверждение с пояснением и кнопкой действия.
///
/// Передайте кнопку с глаголом, например «Удалить», и оформлением `.danger()`
/// или `.primary()`. Обработчик нажатия подключается автоматически.
/// По умолчанию в фокусе «Отмена». Enter активирует только выбранную кнопку.
pub fn confirm_with(
    question: impl Into<SharedString>,
    detail: Option<SharedString>,
    action: impl Fn(&App) -> Button + 'static,
    window: &mut Window,
    cx: &mut App,
    accepted: impl Fn(&mut Window, &mut App) + 'static,
) {
    dismiss_message(window, cx);
    let question = question.into();
    let action_focus = cx.focus_handle();
    let finish = Rc::new(move |w: &mut Window, cx: &mut App| {
        w.close_dialog(cx);
        accepted(w, cx);
    });
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let activate = finish.clone();
        let confirm = action(cx)
            .track_focus(&action_focus)
            .on_click(move |_, w, cx| activate(w, cx));
        let cancel =
            button("cancel", tr(cx, "tn-cancel"), cx).on_click(|_, w, cx| w.close_dialog(cx));
        let focus = action_focus.clone();
        let activate = finish.clone();
        dialog
            .centered()
            .entrance(DialogEntrance::Fade)
            .title(question.clone())
            .when_some(detail.clone(), |dialog, text| dialog.description(text))
            .footer(DialogFooter::new().flex_wrap().child(cancel).child(confirm))
            // AlertDialog вызывает on_ok по Enter даже при фокусе на отмене.
            // Закрываем окно один раз и сразу возвращаем фокус вызывающей кнопке.
            .on_ok(move |_, w, cx| {
                if focus.is_focused(w) {
                    activate(w, cx);
                } else {
                    w.close_dialog(cx);
                }
                false
            })
    });
}
