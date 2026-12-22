use super::*;

pub(super) struct PendingRead {
    pub(super) ticket: uuid::Uuid,
    pub(super) task: tokio::task::AbortHandle,
}

impl Drop for PendingRead {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Workspace {
    pub(super) fn task<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> tokio::task::AbortHandle {
        let task = tokio::spawn(future);
        let handle = task.abort_handle();
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.into()));
            let _ = this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
        handle
    }

    pub(super) fn write(
        &mut self,
        profile: Option<&Profile>,
        future: impl Future<Output = Result<()>> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<()>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.begin_write(profile, cx) else {
            return false;
        };
        self.task(
            future,
            move |s, result, cx| {
                s.writes.remove(&id);
                done(s, result, cx);
            },
            cx,
        );
        true
    }

    pub(super) fn begin_write(
        &mut self,
        profile: Option<&Profile>,
        cx: &mut Context<Self>,
    ) -> Option<uuid::Uuid> {
        if self.transfers.closing() {
            return None;
        }
        if !self.is_current(profile) {
            self.warn("Connection changed. Open the location again", cx);
            return None;
        }
        let id = uuid::Uuid::new_v4();
        self.writes.insert(id, profile.map(|p| p.id.clone()));
        Some(id)
    }

    pub(super) fn error(&mut self, e: impl Into<anyhow::Error>, cx: &mut Context<Self>) {
        self.warn(error_message(&e.into()), cx);
    }

    pub(super) fn warn(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.notice = Some((message.into(), true));
        cx.notify();
    }

    pub(super) fn save(&mut self, next: Settings, cx: &mut Context<Self>) -> bool {
        if let Some(err) = self.settings_error.clone() {
            self.warn(err, cx);
            return false;
        }
        match next.save(&self.settings) {
            Ok(()) => {
                self.settings = next;
                cx.notify();
                true
            }
            Err(err) => {
                self.error(err, cx);
                false
            }
        }
    }

    pub(super) fn load_dialog<T: Send + 'static>(
        &mut self,
        label: impl Into<SharedString>,
        future: impl Future<Output = Result<T>> + Send + 'static,
        show: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = label.into().to_string();
        self.notice = Some((label.clone(), false));
        cx.notify();
        let ticket = uuid::Uuid::new_v4();
        let task = self.window_task(
            future,
            move |s, result, w, cx| {
                if s.dialog.as_ref().is_none_or(|r| r.ticket != ticket) {
                    return;
                }
                s.dialog = None;
                if s.notice.as_ref().is_some_and(|(msg, _)| msg == &label) {
                    s.notice = None;
                }
                match result {
                    Ok(value) => show(s, value, w, cx),
                    Err(e) => s.error(e, cx),
                }
            },
            w,
            cx,
        );
        self.dialog = Some(PendingRead { ticket, task });
    }

    pub(super) fn window_task<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Window, &mut Context<Self>) + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> tokio::task::AbortHandle {
        let task = tokio::spawn(future);
        let handle = task.abort_handle();
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.into()));
            let _ = this.update_in(cx, |s, w, cx| {
                done(s, result, w, cx);
                cx.notify();
            });
        })
        .detach();
        handle
    }

    pub(super) fn refresh_result(&mut self, result: Result<()>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => self.notice = None,
            Err(err) => self.error(err, cx),
        }
        self.refresh_all(cx);
    }
}
