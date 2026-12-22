use super::Autostart;
use crate::{
    Session,
    jobs::{Job, JobState},
};
use gpui::{AppContext, Context, Entity, IntoElement, Render, Window};
use std::io;
use tn_ui::{self as ui, tr};

/// Готовая строка системного автозапуска для `settings::page`.
/// Храните сущность у владельца страницы. Создание только читает состояние ОС.
pub struct AutostartSetting {
    job: Entity<Job<bool, io::Error>>,
}

impl AutostartSetting {
    /// Читает запись ОС в фоне. Файлы и реестр меняются только по нажатию.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let job = cx.new(|_| Job::default());
        cx.observe(&job, |_, _, cx| cx.notify()).detach();
        let setting = Self { job };
        setting.apply(None, cx);
        setting
    }

    fn apply(&self, value: Option<bool>, cx: &mut Context<Self>) {
        if self.job.read(cx).is_running() {
            return;
        }
        let info = cx.global::<Session>().info.clone();
        self.job.update(cx, |job, cx| {
            job.start(cx, move |_| {
                let entry = Autostart::new(&info)?;
                match value {
                    Some(enabled) => entry.set_enabled(enabled),
                    None => entry.enabled(),
                }
            });
        });
    }
}

impl Render for AutostartSetting {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = tr(cx, "tn-autostart");
        match self.job.read(cx).state() {
            JobState::Succeeded(enabled) => ui::toggle_row(
                "tn-autostart",
                label,
                *enabled,
                cx.listener(|this, value: &bool, _, cx| this.apply(Some(*value), cx)),
                cx,
            ),
            JobState::Idle | JobState::Running(_) => {
                ui::setting_row(label, ui::caption(tr(cx, "tn-loading"), cx), cx)
            }
            _ => ui::setting_row(
                tr(cx, "tn-autostart-error"),
                ui::button("tn-autostart-retry", tr(cx, "tn-autostart-reload"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.apply(None, cx))),
                cx,
            ),
        }
    }
}
