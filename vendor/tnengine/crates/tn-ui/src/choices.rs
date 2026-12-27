//! Группы вариантов с общей подписью и управлением с клавиатуры.
use crate::{Glide, glide::ink, row, tokens};
use gpui::{
    App, ElementId, FontWeight, Pixels, SharedString, Window, prelude::*, px, transparent_black,
};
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
    choice_bar(id.into(), label.into(), cx).child(Choices(buttons.into_iter().collect()))
}

#[derive(IntoElement)]
struct Choices(Vec<Button>);

impl RenderOnce for Choices {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let glide = Glide::new("choice-marker", w, cx);
        let selected = self.0.iter().position(Button::is_selected);
        let buttons: Vec<_> = (self.0.into_iter().enumerate())
            .map(|(i, button)| choice_button(i, button, w, cx))
            .collect();
        row(cx)
            .relative()
            .flex_grow_1()
            .min_w_0()
            .gap(px(2.))
            .flex_wrap()
            .child(glide.pill())
            .children(buttons)
            // Нулевой дочерний элемент занимает слой метки.
            .when_some(selected, |s, i| {
                s.on_children_prepainted(move |items, w, _| glide.place(i, items[i + 1], w))
            })
    }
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
        let glide = Glide::new("choice-marker", w, cx);
        let layer = glide.pill();
        let [a, b, c, d] = self.0;
        let mut pairs = Vec::new();
        for (i, buttons) in [[a, b], [c, d]].into_iter().enumerate() {
            let selected = buttons.iter().position(Button::is_selected);
            let glide = glide.clone();
            let mut items = Vec::new();
            for (j, button) in buttons.into_iter().enumerate() {
                let index = 2 * i + j;
                items.push(
                    choice_button(index, button, w, cx)
                        .flex_grow_1()
                        .track_focus(&focus[index]),
                );
            }
            pairs.push(
                row(cx)
                    .flex_grow_1()
                    .gap(px(2.))
                    .flex_wrap()
                    .children(items)
                    .when_some(selected, |s, j| {
                        s.on_children_prepainted(move |items, w, _| {
                            glide.place(2 * i + j, items[j], w)
                        })
                    }),
            );
        }
        // Ширина зависит от контейнера и текста, поэтому проверяем реальный перенос.
        let wrapped = Rc::new(Cell::new(false));
        let layout = wrapped.clone();
        row(cx)
            .relative()
            .w_full()
            .min_w_0()
            .gap(px(2.))
            .flex_wrap()
            .child(layer)
            .children(pairs)
            .on_children_prepainted(move |rows, _, _| {
                layout.set(matches!(rows.as_slice(), [_, a, b] if b.top() >= a.bottom()));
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
        .bg(c.control)
        // Скругление дорожки концентрично метке внутри отступа.
        .rounded(t.control / 2. + TRACK)
        .gap(px(2.))
        .p(TRACK)
}

const TRACK: Pixels = px(4.);

fn choice_button(index: usize, button: Button, w: &mut Window, cx: &mut App) -> Button {
    let t = tokens(cx);
    let c = t.colors;
    let selected = button.is_selected();
    // Надпись меняет цвет вместе с приходом метки. Иначе на середине пути
    // она слилась бы с дорожкой.
    let ink = ink(("choice-ink", index), selected, w, cx);
    button
        .ghost()
        .toggled(selected)
        .rounded(t.control)
        .font_weight(FontWeight::MEDIUM)
        // Фон выбранного варианта рисует общая метка.
        .when(selected, |s| s.bg(transparent_black()))
        .text_color(c.muted.blend(c.surface.opacity(ink)))
}
