//! Метка выбора, которая переезжает к новому варианту вместо мгновенной замены.
use crate::tokens;
use gpui::{
    App, Bounds, ContentMask, Div, ElementId, IntoElement, Pixels, Window, canvas, div, fill,
    point, prelude::*, transparent_black,
};
use gpui_base::{MotionStatus, Transition, TransitionId, TransitionState, transition};
use gpui_component::{ActiveTheme, Selectable, button::Button};
use std::{cell::Cell, rc::Rc, time::Duration};

#[derive(Clone, Copy)]
struct Place {
    key: usize,
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
}

#[derive(Default)]
struct Track {
    place: Cell<Option<Place>>,
    last: Cell<Option<usize>>,
    moving: Cell<bool>,
    position: TransitionState<Bounds<Pixels>>,
}

/// Доля выбора от 0 до 1. Меняется вместе с движением метки и подходит
/// для плавной смены цвета подписи.
pub fn ink(id: impl Into<ElementId>, selected: bool, w: &mut Window, cx: &mut App) -> f32 {
    let motion = &cx.theme().motion;
    let policy = Transition::new(motion.duration_fast).easing(motion.easing_move.clone());
    transition(
        TransitionId::from(id.into()),
        if selected { 1. } else { 0. },
        policy,
        w,
        cx,
    )
}

/// Общая метка выбора для группы кнопок.
///
/// Создайте её с постоянным идентификатором в `render`, добавьте
/// [`layer`](Self::layer) первым дочерним элементом группы и оберните каждую
/// кнопку в [`track`](Self::track). Метка движется только при смене варианта.
/// Прокрутка и изменение размера окна переставляют её сразу. При отключённых
/// анимациях она тоже меняет место без перехода.
#[derive(Clone)]
pub struct Glide(Rc<Track>);

impl Glide {
    /// Возвращает метку, состояние которой сохраняется между кадрами.
    pub fn new(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Self {
        window
            .use_keyed_state(id, cx, |_, _| Self(Rc::default()))
            .read(cx)
            .clone()
    }

    /// Акцентная метка. Рисуется под кнопками, поэтому идёт в группе первой.
    pub fn layer(&self) -> impl IntoElement + use<> {
        self.marker(false)
    }

    /// Тёмная пилюля для групп выбора. В тёмной теме она светлая.
    pub(crate) fn pill(&self) -> impl IntoElement + use<> {
        self.marker(true)
    }

    fn marker(&self, pill: bool) -> impl IntoElement + use<> {
        let reset = self.0.clone();
        let track = self.0.clone();
        // Кнопки сообщают место в prepaint, а рисование начинается после него.
        canvas(
            move |_, _, _| reset.place.set(None),
            move |area, _, w, cx| track.paint(area, pill, w, cx),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Связывает кнопку с меткой. Ключ отличает вариант внутри группы.
    pub fn track(&self, key: usize, button: Button) -> Div {
        let selected = button.is_selected();
        let row = div().flex().w_full().flex_shrink_0().justify_center();
        if !selected {
            return row.child(button);
        }
        let glide = self.clone();
        row.child(
            button
                .bg(transparent_black())
                .border_color(transparent_black()),
        )
        .on_children_prepainted(move |bounds, w, _| glide.place(key, bounds[0], w))
    }

    /// Сообщает место выбранного варианта. Вызывайте из `on_children_prepainted`,
    /// когда обёртка [`track`](Self::track) не подходит.
    pub fn place(&self, key: usize, bounds: Bounds<Pixels>, window: &Window) {
        self.0.place.set(Some(Place {
            key,
            bounds,
            clip: window.content_mask().bounds,
        }));
    }
}

/// Быстрый старт и лёгкий перелёт в конце, как у пружины.
fn settle(progress: f32) -> f32 {
    const BACK: f32 = 1.1;
    let rest = progress - 1.;
    1. + (BACK + 1.) * rest.powi(3) + BACK * rest.powi(2)
}

impl Track {
    fn paint(&self, area: Bounds<Pixels>, pill: bool, w: &mut Window, cx: &mut App) {
        let Some(place) = self.place.get() else {
            self.last.set(None);
            return;
        };
        let t = tokens(cx);
        let changed = self
            .last
            .replace(Some(place.key))
            .is_some_and(|key| key != place.key);
        let moving = changed || self.moving.get();
        let motion = &cx.theme().motion;
        let duration = if moving && t.animations {
            motion.duration_slow
        } else {
            Duration::ZERO
        };
        let policy = Transition::new(duration).ease(settle);
        // Координаты относительно группы не меняются при её прокрутке.
        let target = Bounds::new(
            point(
                place.bounds.origin.x - area.origin.x,
                place.bounds.origin.y - area.origin.y,
            ),
            place.bounds.size,
        );
        let sample = self.position.sample(target, policy, w, cx);
        self.moving.set(sample.status == MotionStatus::Running);
        let bounds = Bounds::new(
            point(
                sample.value.origin.x + area.origin.x,
                sample.value.origin.y + area.origin.y,
            ),
            sample.value.size,
        );
        // В покое метку обрезает та же прокрутка, что и кнопку.
        let clip = if self.moving.get() { area } else { place.clip };
        w.with_content_mask(Some(ContentMask { bounds: clip }), |w| {
            let (color, radius) = if pill {
                (t.colors.text, bounds.size.height / 2.)
            } else {
                (t.colors.fill, t.radius)
            };
            w.paint_quad(fill(bounds, color).corner_radii(radius));
        });
    }
}
