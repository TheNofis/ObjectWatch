use super::*;
use objectwatch::transfer::{Job, Operation};
use tnengine::components::progress::Progress as ProgressBar;
use tnengine::components::tooltip::Tooltip;

fn status(cx: &App, job: &Job, done: u64) -> SharedString {
    let size = job.task.item.size;
    match &job.state {
        Status::Conflict => tr(cx, "ow-exists"),
        Status::Failed(_) => tr(cx, "ow-failed"),
        Status::Incomplete(_) => tr(cx, "ow-incomplete"),
        Status::Complete => tr(cx, "ow-complete"),
        Status::Skipped => tr(cx, "ow-skipped"),
        Status::Cancelled => tr(cx, "ow-cancelled"),
        _ if job.cancelling() => tr(cx, "ow-cancelling"),
        _ if job.paused() => tr(cx, "ow-paused"),
        Status::Queued => tr(cx, "ow-queued"),
        Status::Running if size > 0 && done >= size => tr(cx, "ow-finishing"),
        Status::Running => match job.operation() {
            Operation::Upload => tr(cx, "ow-uploading"),
            Operation::Download => tr(cx, "ow-downloading"),
            Operation::Move => tr(cx, "ow-moving"),
            Operation::Copy => tr(cx, "ow-copying"),
        },
    }
}

fn route(cx: &App, i: usize, transfer: &Transfer, width: Pixels) -> impl IntoElement {
    let route = format!(
        "{}  {}\n{}  {}",
        tr(cx, "ow-from"),
        transfer.from.describe(),
        tr(cx, "ow-target"),
        transfer.to.describe()
    );
    let label = |location: &Location| match location {
        Location::Local(_) => tr(cx, "ow-local"),
        _ => location.label().to_owned().into(),
    };
    h_flex()
        .id(("route", i))
        .w(width)
        .gap_1()
        .tooltip(move |window, cx| {
            Tooltip::new(route.clone())
                .max_w(px(520.))
                .build(window, cx)
        })
        .child(
            text(label(&transfer.from))
                .min_w(px(40.))
                .text_ellipsis_middle(),
        )
        .child(icon(I::ArrowRight).size(px(14.)).flex_shrink_0())
        .child(
            text(label(&transfer.to))
                .min_w(px(40.))
                .text_ellipsis_middle(),
        )
}

impl Workspace {
    fn job_controls(&self, i: usize, job: &Job, cx: &Context<Self>) -> Div {
        let paused = job.paused();
        h_flex()
            .w(px(60.))
            .justify_end()
            .when(job.active() && !job.cancelling(), |el| {
                el.child(
                    tool(
                        ("pause", i),
                        if paused { I::Play } else { I::Pause },
                        if paused {
                            tr(cx, "ow-resume")
                        } else {
                            tr(cx, "ow-pause")
                        },
                    )
                    .on_click(cx.listener(move |s, _, _, cx| s.toggle(Some(i), cx))),
                )
            })
            .when(
                !self.history && !job.cancelling() && !matches!(job.state, Status::Incomplete(_)),
                |el| {
                    el.child(
                        tool(("cancel", i), I::X, tr(cx, "tn-cancel")).on_click(cx.listener(
                            move |s, _, _, cx| {
                                s.transfers.cancel(i);
                                s.pump(cx)
                            },
                        )),
                    )
                },
            )
            .when(job.state == Status::Cancelled, |el| {
                el.child(
                    tool(("retry", i), I::RotateCw, tr(cx, "ow-retry"))
                        .on_click(cx.listener(move |s, _, _, cx| s.retry(i, Retry::Restart, cx))),
                )
            })
    }

    pub(super) fn job_row(
        &self,
        i: usize,
        compact: bool,
        width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let colors = tokens(cx).colors;
        let Some(job) = self.transfers.job(i, self.history) else {
            return div();
        };
        let transfer = &job.task;
        let size = transfer.item.size;
        let done = job.bytes();
        let speed = job.speed();
        let pct = if job.state == Status::Complete {
            100.
        } else {
            // The final buffered part still needs a successful server response.
            (done as f32 * 100. / size.max(1) as f32).min(99.)
        };
        let paused = job.paused();
        let alert = matches!(
            job.state,
            Status::Conflict | Status::Failed(_) | Status::Incomplete(_)
        );
        let eta = if speed == 0 || done >= size {
            "—".into()
        } else {
            let secs = size.saturating_sub(done).div_ceil(speed);
            format!("{:02}:{:02}", secs / 60, secs % 60)
        };
        let progress_color = match job.state {
            Status::Complete => colors.success,
            Status::Running if !paused => colors.accent,
            _ => colors.muted,
        };
        h_flex()
            .h(px(41.))
            .w_full()
            .px_4()
            .gap_3()
            .text_size(px(13.))
            .text_color(colors.muted)
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(browser::file_icon(colors, &transfer.item))
                    .child(
                        text(transfer.name.clone())
                            .min_w_0()
                            .text_color(colors.text)
                            .text_size(px(14.))
                            .text_ellipsis_middle(),
                    ),
            )
            .child(route(cx, i, transfer, width))
            .child(
                h_flex()
                    .w(px(STATUS_WIDTH))
                    .gap_1()
                    .when(alert, |el| {
                        el.text_color(colors.danger).child(icon(I::TriangleAlert))
                    })
                    .when(job.state == Status::Complete, |el| {
                        el.text_color(colors.success).child(icon(I::CircleCheck))
                    })
                    .when(job.state == Status::Running && !paused, |el| {
                        el.text_color(colors.text)
                    })
                    .child(text(status(cx, job, done))),
            )
            .child(
                h_flex()
                    .w(width)
                    .gap_2()
                    .when(alert, |el| {
                        el.child(
                            Button::new(("resolve", i))
                                .small()
                                .label(if job.state == Status::Conflict {
                                    tr(cx, "ow-resolve")
                                } else {
                                    tr(cx, "ow-details")
                                })
                                .on_click(cx.listener(move |s, _, w, cx| s.resolve(i, w, cx))),
                        )
                    })
                    .when(!alert, |el| {
                        el.child(
                            div().flex_1().child(
                                ProgressBar::new(("progress", i))
                                    .accessibility_label(transfer.name.clone())
                                    .color(progress_color)
                                    .small()
                                    .value(pct),
                            ),
                        )
                        .child(
                            text(format!("{pct:.0}%"))
                                .w(px(39.))
                                .text_right()
                                .text_color(colors.text),
                        )
                    }),
            )
            .when(!compact, |el| {
                el.child(
                    text(if speed > 0 {
                        format!("{}/s", bytes(speed))
                    } else {
                        "—".into()
                    })
                    .w(px(100.))
                    .text_right(),
                )
                .child(text(eta).w(px(72.)).text_right())
            })
            .child(self.job_controls(i, job, cx))
    }
}
