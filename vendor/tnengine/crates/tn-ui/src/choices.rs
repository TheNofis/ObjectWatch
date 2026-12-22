//! Группы вариантов с общей подписью и управлением с клавиатуры.
use crate::{row, tokens};
use gpui::{App, ElementId, FontWeight, SharedString, Window, prelude::*, px};
/// Панель GPUI с перемещением фокуса стрелками вдоль выбранной оси.
pub use gpui_base::Toolbar;
use gpui_component::{
    Selectable,
    button::{Button, ButtonVariants},
};
use std::{cell::Cell, rc::Rc};

/// Группа вариантов с общей подписью для экранного диктора.
///
/// Для каждого варианта задайте `.selected(...)` и `.on_click(...)`. Можно
/// смешивать текстовые кнопки и кнопки с иконками. При недостатке места
/// целые кнопки переходят на следующую строку. Стрелки влево и вправо
/// перемещают фокус внутри группы, клавиша Enter подтверждает выбор.
pub fn choice_group(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    buttons: impl IntoIterator<Item = Button>,
    cx: &App,
) -> Toolbar {
    choice_bar(id.into(), label.into(), cx)
        .children(buttons.into_iter().map(|b| choice_button(b, cx)))
}

/// Четыре варианта с переносом попарно. В двух рядах стрелки вверх и вниз
/// перемещают фокус в том же столбце. Панель сама привязывает фокус к кнопкам.
/// Для собственных `FocusHandle` и произвольного числа вариантов есть [`choice_group`].
pub fn choice_pairs(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    buttons: [Button; 4],
    cx: &App,
) -> Toolbar {
    choice_bar(id.into(), label.into(), cx).child(ChoicePairs(buttons))
}

#[derive(IntoElement)]
struct ChoicePairs([Button; 4]);

impl RenderOnce for ChoicePairs {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = w
            .use_keyed_state("choice-focus", cx, |_, cx| {
                [(); 4].map(|_| cx.focus_handle())
            })
            .read(cx)
            .clone();
        let [a, b, c, d] = self.0;
        let pairs = [[a, b], [c, d]]
            .into_iter()
            .enumerate()
            .map(|(i, buttons)| {
                let items = buttons.into_iter().enumerate().map(|(j, button)| {
                    choice_button(button, cx)
                        .flex_grow_1()
                        .track_focus(&focus[2 * i + j])
                });
                row(cx)
                    .flex_grow_1()
                    .gap(px(2.))
                    .flex_wrap()
                    .children(items)
            });
        // Ширина зависит от контейнера и текста, поэтому проверяем реальный перенос.
        let wrapped = Rc::new(Cell::new(false));
        let layout = wrapped.clone();
        row(cx)
            .w_full()
            .min_w_0()
            .gap(px(2.))
            .flex_wrap()
            .children(pairs)
            .on_children_prepainted(move |rows, _, _| {
                layout.set(matches!(rows.as_slice(), [a, b] if b.top() >= a.bottom()));
            })
            .on_key_down(move |event, w, cx| {
                if wrapped.get()
                    && matches!(event.keystroke.key.as_str(), "up" | "down")
                    && let Some(i) = focus.iter().position(|f| f.is_focused(w))
                {
                    let other = &focus[(i + 2) % 4];
                    if other.is_rendered(w) {
                        other.focus(w, cx);
                        cx.stop_propagation();
                    }
                }
            })
    }
}

fn choice_bar(id: ElementId, label: SharedString, cx: &App) -> Toolbar {
    let t = tokens(cx);
    let c = t.colors;
    Toolbar::new(id)
        .flex()
        .items_center()
        .aria_label(label)
        .min_w_0()
        .max_w_full()
        .flex_wrap()
        .bg(c.surface)
        .rounded(t.panel_radius)
        .border_1()
        .border_color(c.border)
        .gap(px(2.))
        .p(px(3.))
}

fn choice_button(button: Button, cx: &App) -> Button {
    let c = tokens(cx).colors;
    let selected = button.is_selected();
    button
        .ghost()
        .toggled(selected)
        .font_weight(FontWeight::MEDIUM)
        .border_1()
        .border_color(c.border.opacity(0.))
        .when(selected, |s| {
            s.bg(c.selected)
                .text_color(c.accent)
                .border_color(c.selection_outline())
        })
}
