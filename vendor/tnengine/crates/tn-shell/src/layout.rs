//! Компоновки собираются из обычных элементов GPUI.
use gpui::{
    App, Bounds, ContentMask, Div, ElementId, FontWeight, IntoElement, Pixels, SharedString,
    Window, canvas, div, fill, linear_color_stop, linear_gradient, prelude::*, px,
    transparent_black,
};
use gpui_component::{
    ActiveTheme, Icon, Placement, Selectable,
    button::{Button, ButtonVariants},
};
use gpui_kit_assets::IconName;
use std::time::Duration;
use tn_ui::{Glide, Toolbar, column, raise, tokens};

/// Рабочая область с фоном и шрифтом темы. Градиент привязан к окну, поэтому
/// у вложенных областей он совпадает без видимой границы.
pub fn page(cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex()
        .flex_col()
        .relative()
        .size_full()
        .min_w_0()
        .min_h_0()
        .text_color(t.colors.text)
        .text_size(t.body)
        .child(
            canvas(
                |_, _, _| {},
                move |area, _, w, _| {
                    let window = Bounds::new(Default::default(), w.viewport_size());
                    w.with_content_mask(Some(ContentMask { bounds: area }), |w| {
                        w.paint_quad(fill(window, t.colors.backdrop()))
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}

/// Отступ парящих панелей от края окна и друг от друга.
pub fn margin(cx: &App) -> Pixels {
    tokens(cx).gap * 1.5
}

/// Высота места под [`dock`] вместе с отступами. Добавьте её снизу внутри
/// прокрутки, чтобы последние элементы страницы не оставались под доком.
pub fn dock_space(cx: &App) -> Pixels {
    let t = tokens(cx);
    t.control + DOCK_EXTRA + t.gap * 2. + margin(cx) * 3.
}

/// Страница на всё окно с доком, который парит у нижнего края.
pub fn docked(content: impl IntoElement, dock: impl IntoElement, cx: &App) -> Div {
    let c = tokens(cx).colors;
    let haze = c.background.blend(c.horizon.opacity(0.85));
    page(cx)
        .child(div().relative().flex_1().min_h_0().w_full().child(content))
        // Дымка гасит прокрученное содержимое под доком.
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(dock_space(cx))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(haze.opacity(0.), 0.),
                    linear_color_stop(haze, 0.8),
                )),
        )
        .child(
            div()
                .absolute()
                .bottom(margin(cx) * 1.5)
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(dock),
        )
}

const DOCK_EXTRA: Pixels = px(12.);

/// Парящая панель навигации с пунктами [`nav_icon`].
///
/// Для каждого пункта задайте `.on_click(...)`. Название раздела появляется над
/// значком при наведении, стрелки влево и вправо перемещают фокус. В узком окне
/// пункты сжимаются. Дополнительные действия добавьте через `.child(...)`.
pub fn dock(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    items: impl IntoIterator<Item = Button>,
    cx: &App,
) -> Toolbar {
    let t = tokens(cx);
    raise(Toolbar::new(id), cx)
        .aria_label(label)
        .occlude()
        .flex()
        .items_center()
        .gap(t.gap * 0.5)
        .p(t.gap)
        // Скругление концентрично пунктам внутри отступа.
        .rounded(t.radius + t.gap)
        .child(Dock(items.into_iter().collect()))
}

#[derive(IntoElement)]
struct Dock(Vec<Button>);

impl RenderOnce for Dock {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let glide = Glide::new("dock-marker", w, cx);
        let gap = t.gap * 0.5;
        let count = self.0.len() as f32;
        let window = w.viewport_size();
        let space = window.width - margin(cx) * 2. - t.gap * 2. - gap * (count - 1.);
        let side = (t.control + DOCK_EXTRA)
            .min(space / count)
            .min((window.height * 0.13).max(px(40.)));
        let selected = self.0.iter().position(Button::is_selected);
        let mut items = Vec::new();
        for (i, button) in self.0.into_iter().enumerate() {
            let button = button
                .size(side)
                .tooltip_placement(Placement::Top)
                .tooltip_show_delay(Duration::from_millis(80))
                .when(selected == Some(i), |s| s.bg(transparent_black()));
            let glide = glide.clone();
            items.push(
                div()
                    .flex_shrink_0()
                    .child(button)
                    .when(selected == Some(i), |s| {
                        s.on_children_prepainted(move |b, w, _| glide.place(i, b[0], w))
                    }),
            );
        }
        div()
            .relative()
            .flex()
            .gap(gap)
            .child(glide.layer())
            .children(items)
    }
}

/// Парящая боковая панель с вертикальной навигацией. Для приложений, где
/// разделам нужны подписи. Отступ от края окна добавляет [`split`].
pub fn sidebar(cx: &App) -> Div {
    let t = tokens(cx);
    raise(column(cx), cx)
        .h_full()
        .rounded(t.panel_radius)
        .p(t.gap * 1.25)
}

/// Две панели. Левая сохраняет заданную ширину вместе с отступами от краёв,
/// правая заполняет остаток.
pub fn split(width: Pixels, left: impl IntoElement, right: impl IntoElement, cx: &App) -> Div {
    page(cx)
        .flex_row()
        .child(
            div()
                .w(width)
                .h_full()
                .flex_shrink_0()
                .p(margin(cx))
                .child(left),
        )
        .child(div().flex_1().min_w_0().h_full().child(right))
}

/// Строка боковой навигации. Выбор и смену экрана контролирует приложение.
/// Оберните пункты в [`tn_ui::Glide`], чтобы выделение переезжало между ними.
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
/// Как и в [`nav_item`], акцентный фон указывает текущий раздел независимо от фокуса.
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
    let side = t.control.max(px(38.));
    Button::new(id)
        .ghost()
        .px_0()
        .rounded(t.radius)
        .accessibility_label(label.clone())
        .selected(selected)
        .aria_selected(selected)
        .tab_stop(true)
        .when(compact, |s| s.size(side).tooltip(label.clone()))
        .when(!compact, |s| s.w_full().h(t.control + t.gap))
        .font_weight(FontWeight::MEDIUM)
        .when(selected, |s| s.bg(t.colors.fill))
        .child(NavContent {
            icon,
            label: (!compact).then_some(label),
            selected,
        })
}

#[derive(IntoElement)]
struct NavContent {
    icon: IconName,
    label: Option<SharedString>,
    selected: bool,
}

impl RenderOnce for NavContent {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = tn_ui::ink("nav-ink", self.selected, w, cx);
        let t = tokens(cx);
        let c = t.colors;
        let compact = self.label.is_none();
        // Подпрыгивает только значок. Сдвиг самой кнопки под указателем
        // сразу закрыл бы её подсказку.
        let hovered = w.use_keyed_state("nav-hover", cx, |_, _| false);
        let lift = tn_ui::spring(
            ElementId::from("nav-lift"),
            if compact && t.animations && *hovered.read(cx) {
                1_f32
            } else {
                0.
            },
            cx.theme().motion.spring_control.with_damping(0.5),
            w,
            cx,
        );
        let icon = Icon::new(self.icon)
            .size((t.body + px(if compact { 5. } else { 2. })) * (1. + 0.15 * lift));
        tn_ui::row(cx)
            .id("nav-content")
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |state, cx| {
                    *state = *over;
                    cx.notify();
                })
            })
            .size_full()
            .gap(t.gap + px(3.))
            .text_color(c.muted.blend(c.on_accent.opacity(ink)))
            .when(compact, |s| s.justify_center())
            .when(!compact, |s| s.px(t.gap * 1.5))
            .child(div().relative().top(px(-3.) * lift).child(icon))
            .children(
                self.label
                    .map(|text| div().min_w_0().truncate().child(text)),
            )
    }
}
