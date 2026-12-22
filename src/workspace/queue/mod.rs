mod resolve;
mod row;
mod view;

use super::*;
use objectwatch::transfer::{Retry, Status, plan};

const STATUS_WIDTH: f32 = 104.;

impl Workspace {
    pub(super) fn enqueue(&mut self, files: Vec<Transfer>, cx: &mut Context<Self>) {
        if files.is_empty() {
            self.notice = Some((tr(cx, "ow-no-changes").to_string(), false));
            cx.notify();
            return;
        }
        if self.transfers.closing() {
            return;
        }
        if files
            .iter()
            .flat_map(|f| [&f.from, &f.to])
            .any(|loc| !self.is_current(loc.profile()))
        {
            return self.warn(tr(cx, "ow-changed").to_string(), cx);
        }
        self.transfers.enqueue(files);
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.collapsed = false;
        self.history = false;
        self.notice = None;
        self.pump(cx);
    }

    pub(super) fn pump(&mut self, cx: &mut Context<Self>) {
        while let Some((id, work)) = self.transfers.start_next(self.settings.speed_limit) {
            self.task(
                work,
                move |s, result, cx| {
                    let quitting = s.transfers.closing();
                    s.transfers.finish(id, result);
                    if quitting && !s.transfers.closing() {
                        s.collapsed = false;
                        s.history = false;
                        s.warn(tr(cx, "ow-check-quit").to_string(), cx);
                    }
                    s.pump(cx);
                    if !s.transfers.running() && !s.transfers.closing() {
                        s.refresh_all(cx);
                    }
                },
                cx,
            );
        }
        let active = self.transfers.active();
        if self.transfers.closing() && active == 0 {
            cx.quit();
            return;
        }
        if let Some(tray) = &self.tray {
            tray.update(&self.transfers, cx);
        }
        if !self.ticking && self.transfers.running() {
            self.ticking = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    if !this
                        .update(cx, |s, cx| {
                            s.ticking = s.transfers.running();
                            cx.notify();
                            s.ticking
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn copy_selection(
        &mut self,
        move_source: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &self.panes[self.active];
        let (Some(from), Some(to)) = (
            pane.location.clone(),
            self.panes[1 - self.active].location.clone(),
        ) else {
            return self.warn(tr(cx, "ow-need-two").to_string(), cx);
        };
        let items = pane.selection();
        if items.is_empty() {
            return self.warn(tr(cx, "ow-select-files").to_string(), cx);
        }
        let count = items.len();
        let copy = move |s: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            s.notice = Some((tr(cx, "ow-preparing").to_string(), false));
            s.task(
                plan(
                    from.clone(),
                    to.clone(),
                    Some(items.clone()),
                    move_source,
                    s.settings.show_hidden,
                ),
                |s, result, cx| match result {
                    Ok(files) => s.enqueue(files, cx),
                    Err(e) => s.error(e, cx),
                },
                cx,
            );
            cx.notify();
        };
        if move_source {
            let dest = self.panes[1 - self.active]
                .location
                .as_ref()
                .unwrap()
                .describe();
            Self::confirm(
                counted(catalog(cx), "ow-move-question", count),
                (
                    tr(cx, "ow-move-detail"),
                    format!("{}  {dest}", tr(cx, "ow-target")),
                ),
                tr(cx, "ow-move"),
                true,
                w,
                cx,
                copy,
            );
        } else {
            copy(self, w, cx)
        }
    }

    pub(super) fn external(&mut self, side: usize, paths: &[PathBuf], cx: &mut Context<Self>) {
        let Some(dest) = self.panes[side].location.clone() else {
            return self.warn(tr(cx, "ow-need-destination").to_string(), cx);
        };
        self.task(
            objectwatch::transfer::external(paths.to_vec(), dest, self.settings.show_hidden),
            |s, result, cx| match result {
                Ok(rows) => s.enqueue(rows, cx),
                Err(e) => s.error(e, cx),
            },
            cx,
        );
    }

    pub(super) fn toggle(&mut self, id: Option<usize>, cx: &mut Context<Self>) {
        self.transfers.toggle(id);
        self.pump(cx);
    }
}
