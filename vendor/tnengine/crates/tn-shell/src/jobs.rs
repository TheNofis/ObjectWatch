//! Фоновые операции с результатом, прогрессом и отменой.
//!
//! Владелец хранит `Entity<Job<T, E>>` и наблюдает за ней через `cx.observe`.
//! Для повторного запуска передавайте фабрику, захватывающую снимок входных данных.
//! Удаление сущности и штатный выход отменяют текущий запуск. Блокирующий код должен сам проверять
//! [`Worker::is_cancelled`] между порциями работы и перед записью результата.
use futures_util::{FutureExt, future::BoxFuture};
use gpui::{AppContext, Context, Subscription, Task};
use smol::channel;
use std::{
    io,
    panic::AssertUnwindSafe,
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Состояние операции. Ошибка приложения сохраняет исходный тип.
#[derive(Debug, PartialEq, Eq)]
pub enum JobState<T, E> {
    /// Операция ещё не запущена.
    Idle,
    /// Процент выполнения от 0 до 100 либо неизвестная длительность.
    Running(Option<u8>),
    /// Результат последнего запуска.
    Succeeded(T),
    /// Операция вернула ошибку.
    Failed(E),
    /// В задаче произошла паника с раскруткой стека.
    Panicked,
    /// Запуск отменён. Его результат больше не попадёт в интерфейс.
    Cancelled,
}

/// Сигнал отмены и отправитель прогресса одного запуска.
#[derive(Clone)]
pub struct Worker {
    cancelled: Arc<AtomicBool>,
    progress: channel::Sender<u8>,
}

impl Worker {
    /// Возвращает true после отмены, замены операции или удаления её владельца.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Отправляет процент без блокировки. В очереди остаётся только последнее значение.
    pub fn report(&self, percent: u8) {
        let _ = self.progress.force_send(percent.min(100));
    }
}

struct Active {
    cancelled: Arc<AtomicBool>,
    _background: Task<()>,
    _driver: Task<()>,
    _on_quit: Subscription,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

type Work<T, E> = Arc<dyn Fn(Worker) -> BoxFuture<'static, Result<T, E>> + Send + Sync>;

/// Одна заменяемая фоновая операция. Для параллельной работы создайте несколько сущностей.
pub struct Job<T, E> {
    state: JobState<T, E>,
    active: Option<Active>,
    retry: Option<Work<T, E>>,
}

impl<T, E> Default for Job<T, E> {
    fn default() -> Self {
        Self {
            state: JobState::Idle,
            active: None,
            retry: None,
        }
    }
}

impl<T: Send + 'static, E: Send + 'static> Job<T, E> {
    /// Текущее состояние и, если работа завершена, результат.
    pub fn state(&self) -> &JobState<T, E> {
        &self.state
    }

    /// Есть ли незавершённая операция.
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    /// Выполняет синхронную работу в пуле для блокирующих операций.
    /// При замене задачи старый результат отбрасывается даже без проверки отмены работником.
    pub fn start(
        &mut self,
        cx: &mut Context<Self>,
        work: impl Fn(Worker) -> Result<T, E> + Send + Sync + 'static,
    ) {
        let work = Arc::new(work);
        self.start_async(cx, move |worker| {
            let work = work.clone();
            smol::unblock(move || work(worker))
        });
    }

    /// Запускает будущую операцию на фоновом исполнителе GPUI.
    /// Отмена освобождает future. Внутри неё не блокируйте поток.
    pub fn start_async<F>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl Fn(Worker) -> F + Send + Sync + 'static,
    ) where
        F: Future<Output = Result<T, E>> + Send + 'static,
    {
        self.launch(cx, Arc::new(move |worker| work(worker).boxed()));
    }

    fn launch(&mut self, cx: &mut Context<Self>, work: Work<T, E>) {
        self.active = None;
        self.state = JobState::Running(None);
        self.retry = Some(work.clone());
        let cancelled = Arc::new(AtomicBool::new(false));
        let (progress, updates) = channel::bounded(1);
        let worker = Worker {
            cancelled: cancelled.clone(),
            progress: progress.clone(),
        };
        // Задача принадлежит Active напрямую. При закрытии приложения отмена
        // не зависит от того, успеет ли главный поток ещё раз опросить driver.
        let (complete, result) = channel::bounded(1);
        let background = cx.background_spawn(async move {
            let result = AssertUnwindSafe(async move { work(worker).await })
                .catch_unwind()
                .await;
            let _ = complete.try_send(result);
            // Копия Worker у вызывающего кода не должна задерживать завершение.
            progress.close();
        });
        let stopped = result.clone();
        let on_quit = cx.on_app_quit(move |job, _| {
            if job.active.take().is_some() {
                job.state = JobState::Cancelled;
            }
            // Канал закрывается при освобождении future, в том числе Child
            // с kill_on_drop. Блокирующий вызов в пуле может завершиться позже.
            let stopped = stopped.clone();
            async move {
                let _ = stopped.recv().await;
            }
        });
        let token = cancelled.clone();
        let driver = cx.spawn(async move |owner, cx| {
            while let Ok(percent) = updates.recv().await {
                if token.load(Ordering::Acquire) {
                    return;
                }
                let _ = owner.update(cx, |job, cx| {
                    if !matches!(job.state, JobState::Running(Some(n)) if n == percent) {
                        job.state = JobState::Running(Some(percent));
                        cx.notify();
                    }
                });
            }
            let Ok(outcome) = result.recv().await else {
                return;
            };
            if token.load(Ordering::Acquire) {
                return;
            }
            let _ = owner.update(cx, |job, cx| {
                job.active = None;
                job.state = match outcome {
                    Ok(Ok(value)) => {
                        job.retry = None;
                        JobState::Succeeded(value)
                    }
                    Ok(Err(err)) => JobState::Failed(err),
                    Err(_) => JobState::Panicked,
                };
                cx.notify();
            });
        });
        self.active = Some(Active {
            cancelled,
            _background: background,
            _driver: driver,
            _on_quit: on_quit,
        });
        cx.notify();
    }

    /// Отменяет активный запуск. Повторная отмена безопасна.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.active.take().is_some() {
            self.state = JobState::Cancelled;
            cx.notify();
        }
    }

    /// Повторяет операцию после ошибки или отмены с теми же входными данными.
    /// Возвращает false, если повтор сейчас недоступен.
    pub fn retry(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_running()
            && let Some(work) = self.retry.take()
        {
            self.launch(cx, work);
            return true;
        }
        false
    }

    /// Отменяет работу и освобождает результат и сохранённые входные данные.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        *self = Self::default();
        cx.notify();
    }
}

impl Job<ExitStatus, io::Error> {
    /// Запускает дочерний процесс без оболочки с закрытыми стандартными потоками.
    /// Отмена и штатный выход завершают прямой дочерний процесс.
    /// Ненулевой код возвращается как ошибка.
    pub fn start_process(
        &mut self,
        cx: &mut Context<Self>,
        command: impl Fn() -> Command + Send + Sync + 'static,
    ) {
        self.start_async(cx, move |_| {
            let mut command = smol::process::Command::from(command());
            async move {
                let status = command
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .reap_on_drop(true)
                    .status()
                    .await?;
                if !status.success() {
                    return Err(io::Error::other(status.to_string()));
                }
                Ok(status)
            }
        });
    }
}
