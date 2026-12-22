//! Обновление установленного приложения из публичного GitHub-репозитория.
//!
//! Без `Application::updates` оболочка не обращается в сеть. Приложение
//! продолжает работать до штатного закрытия. Новая версия действует при следующем запуске.
use crate::{
    Session,
    jobs::{Job, JobState},
    preferences, update_preferences,
};
use gpui::{App, AppContext, Div, Global, SharedString, Subscription, Task, prelude::*};
use gpui_component::button::ButtonVariants;
use std::{sync::Arc, time::Duration};
use tn_core::AppInfo;
use tn_ui::{self as ui, tokens, tr};
pub use tn_update::{GitHubReleases, Installer, Release, TARGET, UpdateError};

const AUTO: &str = "tn.updates.enabled";
const PERIOD: Duration = Duration::from_secs(6 * 3600);

/// Режим обновлений приложения.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateMode {
    /// Проверка и установка только по кнопкам в настройках.
    Manual,
    /// Проверять при запуске и затем раз в шесть часов. Установка по кнопке.
    Confirm,
    /// Проверять и устанавливать в фоне. Приложение само решает, когда завершаться.
    Automatic,
}

/// Параметры обновления одного приложения.
pub struct Updates {
    source: GitHubReleases,
    mode: UpdateMode,
}

impl Updates {
    /// Автоматическая проверка и установка подписанных выпусков.
    /// Укажите `owner/repo`, имя программы без расширения и открытый ключ Ed25519 в hex.
    pub fn github(repository: &str, binary: &str, public_key: &str) -> Result<Self, UpdateError> {
        Ok(Self {
            source: GitHubReleases::new(repository, binary, public_key)?,
            mode: UpdateMode::Automatic,
        })
    }

    /// Выбирает режим проверки и установки.
    pub fn mode(mut self, mode: UpdateMode) -> Self {
        self.mode = mode;
        self
    }

    pub(crate) fn validate(&self, info: &AppInfo) -> Result<(), UpdateError> {
        self.source.validate_app(&info.id, &info.version)
    }
}

/// Состояние обновления, доступное как для стандартного, так и для собственного экрана.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Репозиторий не подключён.
    Disabled,
    /// Проверок ещё не было.
    Idle,
    /// Идёт проверка версии и подписи.
    Checking,
    /// Установлена актуальная версия.
    Current,
    /// Проверенная версия доступна для загрузки.
    Available(String),
    /// Загрузка и установка. Значение от 0 до 100.
    Installing(u8),
    /// Версия установлена и будет запущена при следующем открытии.
    Installed(String),
    /// Проверка или загрузка прервана до замены файла.
    Cancelled,
    /// Ключ локализованного описания ошибки.
    Failed(&'static str),
}

enum Outcome {
    Current,
    Available(Release),
    Installed(String),
}

struct Controller {
    config: Updates,
    job: gpui::Entity<Job<Outcome, UpdateError>>,
    installer: Option<Arc<Installer>>,
    _observer: Subscription,
    timer: Option<Task<()>>,
}

impl Global for Controller {}

pub(crate) fn init(config: Updates, cx: &mut App) {
    let job = cx.new(|_| Job::default());
    let observer = cx.observe(&job, |_, cx| {
        if matches!(status(cx), Status::Available(_)) && mode(cx) == UpdateMode::Automatic {
            install(cx);
        }
        cx.refresh_windows();
    });
    cx.set_global(Controller {
        config,
        job,
        installer: None,
        _observer: observer,
        timer: None,
    });
    cx.on_app_quit(|cx| {
        let service = cx.global_mut::<Controller>();
        service.timer = None;
        if let Some(installer) = service.installer.take() {
            installer.shutdown();
        }
        service.job.clone().update(cx, Job::cancel);
        std::future::ready(())
    })
    .detach();
}

fn mode(cx: &App) -> UpdateMode {
    if !cx.global::<Session>().can_save() || preferences(cx).switches.get(AUTO) == Some(&false) {
        UpdateMode::Manual
    } else {
        cx.global::<Controller>().config.mode
    }
}

pub(crate) fn start(cx: &mut App) {
    let Some(service) = cx.try_global::<Controller>() else {
        return;
    };
    if service.config.mode == UpdateMode::Manual {
        return;
    }
    if mode(cx) != UpdateMode::Manual {
        check(cx);
    }
    let timer = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(PERIOD).await;
            let done = cx.update(|cx| {
                if matches!(status(cx), Status::Disabled | Status::Installed(_)) {
                    return true;
                }
                if mode(cx) != UpdateMode::Manual {
                    check(cx);
                }
                false
            });
            if done {
                break;
            }
        }
    });
    cx.global_mut::<Controller>().timer = Some(timer);
}

/// Запрашивает выпуск. Параллельные проверки и повторная установка до перезапуска исключены.
pub fn check(cx: &mut App) {
    let Some(service) = cx.try_global::<Controller>() else {
        return;
    };
    if service.job.read(cx).is_running() || matches!(status(cx), Status::Installed(_)) {
        return;
    }
    let info = cx.global::<Session>().info.clone();
    let source = service.config.source.clone();
    let job = service.job.clone();
    cx.global_mut::<Controller>().installer = None;
    job.update(cx, |job, cx| {
        job.start(cx, move |worker| {
            if worker.is_cancelled() {
                return Err(UpdateError::Cancelled);
            }
            Ok(match source.check(&info.id, &info.version)? {
                Some(release) => Outcome::Available(release),
                None => Outcome::Current,
            })
        });
    });
}

/// Прерывает проверку. Начатая установка завершается независимо от переключения страниц.
pub fn cancel_check(cx: &mut App) {
    if matches!(status(cx), Status::Checking) {
        cx.global::<Controller>()
            .job
            .clone()
            .update(cx, Job::cancel);
    }
}

/// Прерывает проверку или загрузку. После начала замены файла отмена недоступна.
pub fn cancel(cx: &mut App) {
    let Some(service) = cx.try_global::<Controller>() else {
        return;
    };
    if let Some(installer) = &service.installer {
        if installer.cancel() {
            service.job.clone().update(cx, Job::cancel);
        }
    } else {
        cancel_check(cx);
    }
}

/// Запускает установку только для версии с проверенной подписью.
pub fn install(cx: &mut App) {
    let Some(service) = cx.try_global::<Controller>() else {
        return;
    };
    let job = service.job.clone();
    let JobState::Succeeded(Outcome::Available(release)) = job.read(cx).state() else {
        return;
    };
    let version = release.version().to_owned();
    let installer = Arc::new(release.installer());
    cx.global_mut::<Controller>().installer = Some(installer.clone());
    job.update(cx, |job, cx| {
        job.start(cx, move |worker| {
            installer.run(|percent| {
                worker.report(percent);
                !worker.is_cancelled()
            })?;
            Ok(Outcome::Installed(version.clone()))
        });
    });
}

/// Возвращает текущее состояние без побочных эффектов и ввода-вывода.
pub fn status(cx: &App) -> Status {
    let Some(service) = cx.try_global::<Controller>() else {
        return Status::Disabled;
    };
    match service.job.read(cx).state() {
        JobState::Idle => Status::Idle,
        JobState::Running(percent) if service.installer.is_some() => {
            Status::Installing(percent.unwrap_or_default())
        }
        JobState::Running(_) => Status::Checking,
        JobState::Succeeded(Outcome::Installed(version)) => Status::Installed(version.clone()),
        JobState::Succeeded(Outcome::Current) => Status::Current,
        JobState::Succeeded(Outcome::Available(release)) => {
            Status::Available(release.version().to_owned())
        }
        JobState::Cancelled | JobState::Failed(UpdateError::Cancelled) => Status::Cancelled,
        JobState::Failed(error) => Status::Failed(error_key(error)),
        JobState::Panicked => Status::Failed("tn-update-failed"),
    }
}

fn error_key(err: &UpdateError) -> &'static str {
    match err {
        UpdateError::Signature | UpdateError::Integrity => "tn-update-integrity",
        UpdateError::Asset | UpdateError::Unsupported => "tn-update-unsupported",
        UpdateError::Io(_) => "tn-update-write",
        UpdateError::Http(403 | 429) => "tn-update-limit",
        UpdateError::Http(404) => "tn-update-missing",
        UpdateError::Network | UpdateError::Http(_) => "tn-update-network",
        UpdateError::Configuration | UpdateError::Metadata => "tn-update-invalid",
        UpdateError::Busy => "tn-update-busy",
        UpdateError::Cancelled => "tn-update-cancelled",
    }
}

/// Раздел настроек. Возвращает None, если приложение не подключило обновления.
pub fn section(cx: &App) -> Option<Div> {
    let service = cx.try_global::<Controller>()?;
    let state = status(cx);
    let automatic = service.config.mode;
    let enabled = mode(cx) != UpdateMode::Manual;
    let label: SharedString = match &state {
        Status::Disabled => return None,
        Status::Idle => tr(cx, "tn-update-idle"),
        Status::Checking => tr(cx, "tn-update-checking"),
        Status::Available(v) => format!("{} {v}", tr(cx, "tn-update-available")).into(),
        Status::Current => tr(cx, "tn-update-current"),
        Status::Installing(p) => format!("{} {p}%", tr(cx, "tn-update-installing")).into(),
        Status::Installed(v) => format!(
            "{} {v}. {}",
            tr(cx, "tn-update-installed"),
            tr(cx, "tn-update-restart")
        )
        .into(),
        Status::Failed(key) => tr(cx, key),
        Status::Cancelled => tr(cx, "tn-update-cancelled"),
    };
    let action = match state {
        Status::Available(_) => Some(
            ui::button("tn-update-install", tr(cx, "tn-update-install"), cx)
                .primary()
                .on_click(|_, _, cx| install(cx)),
        ),
        Status::Checking | Status::Installing(0..=99) => Some(
            ui::button("tn-update-cancel", tr(cx, "tn-cancel"), cx).on_click(|_, _, cx| cancel(cx)),
        ),
        Status::Installing(_) | Status::Installed(_) => None,
        _ => Some(
            ui::button(
                "tn-update-check",
                tr(
                    cx,
                    if matches!(state, Status::Failed(_)) {
                        "tn-retry"
                    } else {
                        "tn-update-check"
                    },
                ),
                cx,
            )
            .on_click(|_, _, cx| check(cx)),
        ),
    };
    let t = tokens(cx);
    Some(
        ui::column(cx)
            .gap(t.gap)
            .child(ui::divider(cx))
            .child(ui::heading(tr(cx, "tn-update-title"), cx))
            .when(
                automatic != UpdateMode::Manual && cx.global::<Session>().can_save(),
                |s| {
                    let text = tr(
                        cx,
                        if automatic == UpdateMode::Automatic {
                            "tn-update-auto"
                        } else {
                            "tn-update-auto-check"
                        },
                    );
                    s.child(ui::toggle_row(
                        "tn-auto-updates",
                        text,
                        enabled,
                        |value, w, cx| {
                            update_preferences(w, cx, |p| {
                                p.switches.insert(AUTO.to_owned(), *value);
                            });
                            if *value { check(cx) } else { cancel_check(cx) }
                        },
                        cx,
                    ))
                },
            )
            .child(
                ui::row(cx)
                    .justify_between()
                    .flex_wrap()
                    .child(
                        gpui::div()
                            .min_w_0()
                            .max_w_full()
                            .text_color(if matches!(state, Status::Failed(_)) {
                                t.colors.danger
                            } else {
                                t.colors.muted
                            })
                            .child(label),
                    )
                    .children(action),
            ),
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::QuitMode;
    use smol::Timer;
    use std::{cell::Cell, rc::Rc};
    use tn_core::{AppPaths, Preferences};

    #[test]
    fn disabled_manual_and_automatic_modes_share_one_job() {
        let temp = tempfile::tempdir().unwrap();
        let paths = AppPaths {
            config: temp.path().join("config"),
            data: temp.path().join("data"),
            cache: temp.path().join("cache"),
            logs: temp.path().join("logs"),
        };
        let passed = Rc::new(Cell::new(false));
        let result = passed.clone();
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                assert_eq!(status(cx), Status::Disabled);
                assert!(section(cx).is_none());
                check(cx);
                install(cx);
                cancel_check(cx);
                start(cx);

                let mut info = AppInfo::new("Example");
                let public = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
                let config = Updates::github("example/app", "app", public).unwrap();
                assert!(config.validate(&info).is_err());
                info.version = "1.0.0".to_owned();
                config.validate(&info).unwrap();
                cx.set_global(Session::load(info, paths, Preferences::default()));
                init(config.mode(UpdateMode::Manual), cx);
                start(cx);
                assert!(cx.global::<Controller>().timer.is_none());
                assert_eq!(status(cx), Status::Idle);

                cx.global_mut::<Controller>().config.mode = UpdateMode::Automatic;
                cx.global_mut::<Session>()
                    .preferences
                    .switches
                    .insert(AUTO.into(), false);
                start(cx);
                assert_eq!(mode(cx), UpdateMode::Manual);
                assert_eq!(status(cx), Status::Idle);
                cx.global_mut::<Session>().preferences.switches.remove(AUTO);
                assert_eq!(mode(cx), UpdateMode::Automatic);
                cx.global_mut::<Session>().save_state = crate::SaveState::ReadOnly;
                assert_eq!(mode(cx), UpdateMode::Manual);
                cx.global_mut::<Session>().save_state = crate::SaveState::Saved;

                let job = cx.global::<Controller>().job.clone();
                job.update(cx, |job, cx| {
                    job.start_async(cx, |_| std::future::pending())
                });
                check(cx);
                install(cx);
                assert_eq!(status(cx), Status::Checking);
                cancel_check(cx);
                assert_eq!(status(cx), Status::Cancelled);
                job.update(cx, |job, cx| {
                    job.start_async(cx, |_| std::future::pending())
                });
                cancel(cx);
                assert_eq!(status(cx), Status::Cancelled);
                job.update(cx, |job, cx| {
                    job.start_async(cx, |_| async { Ok(Outcome::Installed("1.2.0".into())) });
                });
                cx.spawn(async move |cx| {
                    for _ in 0..500 {
                        if cx.update(|cx| matches!(status(cx), Status::Installed(_))) {
                            break;
                        }
                        Timer::after(Duration::from_millis(5)).await;
                    }
                    cx.update(|cx| {
                        check(cx);
                        install(cx);
                        cancel(cx);
                        result.set(status(cx) == Status::Installed("1.2.0".into()));
                        cx.quit();
                    });
                })
                .detach();
            });
        assert!(passed.get());
    }
}
