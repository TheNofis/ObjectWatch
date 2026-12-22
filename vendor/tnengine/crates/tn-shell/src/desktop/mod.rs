//! Системные функции приложения. Доступны при включении Cargo-функции `desktop`.
//!
//! Создайте одну сущность [`Desktop`] у корневого представления. Подпишитесь
//! на [`DesktopEvent`] через `cx.subscribe_in` и наблюдайте за статусом через
//! `cx.observe`. Удаление сущности освобождает значок и горячие клавиши.
//! Обработчик приложения сам решает, когда активировать или закрывать окно.
mod autostart;
mod setting;
mod shortcuts;
mod tray;

pub use autostart::Autostart;
pub(crate) use autostart::launch_path;
pub use gpui::{SystemNotification, SystemNotificationAction, SystemNotificationResponse};
pub use setting::AutostartSetting;
pub use shortcuts::Shortcut;
pub use tray::Tray;

use gpui::{App, Context, EventEmitter, SharedString, Task};
use smol::channel::{self, Sender};

/// Публикует системное уведомление. Повторный тег заменяет предыдущее на поддерживаемых ОС.
/// Для кнопок используйте `cx.show_system_notification`, для ответа — `cx.on_system_notification_response`.
/// ОС может запретить показ.
pub fn notify(
    tag: impl Into<SharedString>,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    cx: &App,
) {
    cx.show_system_notification(SystemNotification {
        tag: tag.into(),
        title: title.into(),
        body: body.into(),
        actions: Vec::new(),
    });
}

/// Снимает уведомление, если платформа поддерживает удаление по тегу.
pub fn dismiss(tag: &str, cx: &App) {
    cx.dismiss_system_notification(tag).detach();
}

/// События рабочего стола. Ключи меню и сочетаний не зависят от языка.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopEvent {
    /// Нажатие основной кнопки на значке.
    Activate,
    /// Выбор команды из меню значка.
    Menu(String),
    /// Срабатывание глобального сочетания.
    Shortcut(String),
}

/// Состояние отдельной системной функции.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Status {
    /// Функция отключена.
    #[default]
    Off,
    /// Идёт регистрация или запрос разрешения.
    Connecting,
    /// Регистрация успешна.
    Ready,
    /// Недопустимый формат или повторный идентификатор.
    Invalid,
    /// Комбинация уже занята.
    Conflict,
    /// Система не предоставила доступ или служба недоступна.
    Unavailable,
}

enum Message {
    Status(Status),
    Event(DesktopEvent),
}

#[derive(Default)]
struct Service {
    status: Status,
    _task: Option<Task<()>>,
}

impl Service {
    fn connect<F>(
        cx: &mut Context<Desktop>,
        select: fn(&mut Desktop) -> &mut Self,
        run: impl FnOnce(Sender<Message>) -> F + 'static,
    ) -> Self
    where
        F: Future<Output = Status> + 'static,
    {
        let (sender, events) = channel::bounded(64);
        let task = cx.spawn(async move |owner, cx| {
            let status = smol::future::or(run(sender), async {
                while let Ok(message) = events.recv().await {
                    if owner
                        .update(cx, |this, cx| match message {
                            Message::Status(status) => {
                                select(this).status = status;
                                cx.notify();
                            }
                            Message::Event(event) => cx.emit(event),
                        })
                        .is_err()
                    {
                        return Status::Off;
                    }
                }
                Status::Unavailable
            })
            .await;
            let _ = owner.update(cx, |this, cx| {
                select(this).status = status;
                cx.notify();
            });
        });
        Self {
            status: Status::Connecting,
            _task: Some(task),
        }
    }
}

/// Системные подключения приложения. По умолчанию обе функции отключены.
#[derive(Default)]
pub struct Desktop {
    tray: Service,
    shortcuts: Service,
}

impl EventEmitter<DesktopEvent> for Desktop {}

impl Desktop {
    /// Текущее состояние значка.
    pub fn tray_status(&self) -> Status {
        self.tray.status
    }

    /// Состояние регистрации сочетаний во всей системе.
    pub fn shortcut_status(&self) -> Status {
        self.shortcuts.status
    }

    /// Заменяет значок вместе с его меню. Передайте None, чтобы убрать значок.
    pub fn set_tray(&mut self, tray: Option<Tray>, cx: &mut Context<Self>) {
        self.tray = Service::default();
        if let Some(tray) = tray {
            if tray.valid() {
                self.tray =
                    Service::connect(cx, |this| &mut this.tray, move |tx| tray::run(tray, tx));
            } else {
                self.tray.status = Status::Invalid;
            }
        }
        cx.notify();
    }

    /// Заменяет набор глобальных сочетаний. Пустой набор снимает регистрацию.
    /// На Wayland система может запросить разрешение или предложить альтернативные клавиши.
    pub fn set_shortcuts(
        &mut self,
        shortcuts: impl IntoIterator<Item = Shortcut>,
        cx: &mut Context<Self>,
    ) {
        self.shortcuts = Service::default();
        let shortcuts = shortcuts.into_iter().collect::<Vec<_>>();
        if !shortcuts.is_empty() {
            if shortcuts::valid(&shortcuts) {
                self.shortcuts = Service::connect(
                    cx,
                    |this| &mut this.shortcuts,
                    move |tx| shortcuts::run(shortcuts, tx),
                );
            } else {
                self.shortcuts.status = Status::Invalid;
            }
        }
        cx.notify();
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
