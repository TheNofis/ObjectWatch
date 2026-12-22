use crate::{Translations, input};
use gpui::{App, AppContext, Context, Entity, EventEmitter, ParentElement, SharedString, Window};
use gpui_component::{
    form::Field,
    input::{InputEvent, InputState},
};
use tn_core::Form;

/// Успешная отправка через кнопку или Enter. Данные доступны у отправителя события.
pub struct FormSubmit;

/// Владелец полей ввода и правил проверки одной формы.
/// Создайте сущность один раз и наблюдайте за ней через `cx.observe`.
pub struct FormInputs<K> {
    form: Form<K>,
    inputs: Vec<(K, Entity<InputState>)>,
}

impl<K: 'static> EventEmitter<FormSubmit> for FormInputs<K> {}

impl<K: Copy + Eq + 'static> FormInputs<K> {
    /// Создаёт отдельную сущность ввода для каждого поля схемы.
    pub fn new(form: Form<K>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut inputs = Vec::new();
        for id in form.ids() {
            let input =
                cx.new(|cx| InputState::new(window, cx).default_value(form.value(id).to_owned()));
            cx.subscribe_in(
                &input,
                window,
                move |this, input, event: &InputEvent, w, cx| {
                    match event {
                        InputEvent::Change => this.form.set(id, input.read(cx).value().to_string()),
                        InputEvent::Blur => this.form.touch(id),
                        InputEvent::PressEnter { .. } => return this.submit(w, cx),
                        InputEvent::Focus => return,
                    }
                    cx.notify();
                },
            )
            .detach();
            inputs.push((id, input));
        }
        Self { form, inputs }
    }

    /// Проверки, значения и состояние сохранения формы.
    pub fn form(&self) -> &Form<K> {
        &self.form
    }

    /// Поле для настройки фокуса, маски и подсказки. Для изменения текста используйте [`Self::set`].
    pub fn input(&self, id: K) -> &Entity<InputState> {
        &self
            .inputs
            .iter()
            .find(|(key, _)| *key == id)
            .expect("unknown form field")
            .1
    }

    /// Обновляет текст в модели и элементе ввода.
    pub fn set(&mut self, id: K, value: impl Into<String>, w: &mut Window, cx: &mut Context<Self>) {
        let value = value.into();
        let value = self.input(id).update(cx, |input, cx| {
            input.set_value(value, w, cx);
            input.value()
        });
        self.form.set(id, value.to_string());
        cx.notify();
    }

    /// Выводит прикладную ошибку на текущем языке до следующего редактирования поля.
    pub fn set_error(&mut self, id: K, key: &'static str, cx: &mut Context<Self>) {
        self.form.set_error(id, key);
        cx.notify();
    }

    /// Поле gpui-component с подписью, признаком обязательности и локализованной ошибкой.
    pub fn field(&self, id: K, label: impl Into<SharedString>, cx: &App) -> Field {
        let label = label.into();
        let mut field = Field::new()
            .label(label.clone())
            .required(self.form.is_required(id));
        let mut accessible = label;
        if let Some(error) = self.form.visible_error(id) {
            let message = error.message(&cx.global::<Translations>().0);
            accessible = format!("{accessible}. {message}").into();
            field = field.error(message);
        }
        field.child(input(self.input(id), cx).aria_label(accessible))
    }

    /// Проверяет текущий ввод. Переводит фокус на первую ошибку или отправляет [`FormSubmit`].
    pub fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for (id, input) in &self.inputs {
            self.form.set(*id, input.read(cx).value().to_string());
        }
        match self.form.validate() {
            Ok(()) => cx.emit(FormSubmit),
            Err(id) => self.input(id).update(cx, |field, cx| field.focus(w, cx)),
        }
        cx.notify();
    }

    /// Принимает сохранённые значения за исходные. При ошибке возвращает идентификатор поля.
    pub fn accept(&mut self, cx: &mut Context<Self>) -> Result<(), K> {
        let result = self.form.accept();
        cx.notify();
        result
    }

    /// Возвращает исходный текст во все поля и убирает ошибки.
    pub fn reset(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.form.reset();
        for (id, input) in &self.inputs {
            input.update(cx, |field, cx| {
                field.set_value(self.form.value(*id).to_owned(), w, cx)
            });
        }
        cx.notify();
    }
}
