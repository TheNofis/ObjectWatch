use super::*;
use crate::plan::plan;
use gpui_component::progress::Progress as ProgressBar;
use gpui_component::tab::{Tab, TabBar};
use gpui_component::tooltip::Tooltip;

const STATUS_WIDTH: f32 = 104.;

#[derive(PartialEq)]
enum Status {
    Queued,
    Running,
    Conflict,
    Failed(String),
    Complete,
    Skipped,
    Cancelled,
}

pub(super) struct Job {
    task: Transfer,
    state: Status,
    pub(super) progress: Arc<Progress>,
    started: Instant,
    paused_at: Option<Instant>,
}

fn alternate_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} (copy).{ext}"),
        _ => format!("{name} (copy)"),
    }
}

impl Job {
    fn done(&self) -> bool {
        matches!(
            self.state,
            Status::Complete | Status::Skipped | Status::Cancelled
        )
    }
    fn paused(&self) -> bool {
        self.paused_at.is_some()
    }
    fn set_paused(&mut self, pause: bool) {
        if pause == self.paused() {
            return;
        }
        if pause {
            self.paused_at = Some(Instant::now());
        } else if let Some(at) = self.paused_at.take() {
            self.started += at.elapsed();
        }
        self.progress.paused.store(pause, Relaxed);
    }
    pub(super) fn active(&self) -> bool {
        matches!(self.state, Status::Queued | Status::Running)
    }
    pub(super) fn uses(&self, id: &str) -> bool {
        [&self.task.from, &self.task.to]
            .iter()
            .any(|loc| loc.profile_id() == Some(id))
    }
    fn speed(&self) -> u64 {
        if self.state != Status::Running || self.paused() {
            return 0;
        }
        (self.progress.bytes.load(Relaxed) as f64 / self.started.elapsed().as_secs_f64().max(0.1))
            as u64
    }
    fn action(&self) -> &'static str {
        match (&self.task.from, &self.task.to) {
            (Location::Local(_), Location::S3(..) | Location::Files(..)) => "Uploading",
            (Location::S3(..) | Location::Files(..), Location::Local(_)) => "Downloading",
            _ if self.task.move_source => "Moving",
            _ => "Copying",
        }
    }
}

impl Workspace {
    pub(super) fn enqueue(&mut self, files: Vec<Transfer>, cx: &mut Context<Self>) {
        if files.is_empty() {
            self.notice = Some(("No changes to transfer".into(), false));
            cx.notify();
            return;
        }
        if self.quitting {
            return;
        }
        if files
            .iter()
            .flat_map(|f| [&f.from, &f.to])
            .any(|loc| !self.is_current(loc))
        {
            return self.warn("Connection changed. Select the files again", cx);
        }
        self.jobs.extend(files.into_iter().map(|task| Job {
            task,
            state: Status::Queued,
            progress: Arc::default(),
            started: Instant::now(),
            paused_at: None,
        }));
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let was_running = self.jobs.iter().any(|j| j.state == Status::Running);
        self.collapsed = false;
        self.history = false;
        self.notice = None;
        self.pump(cx);
        if !was_running {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(300))
                        .await;
                    if !this
                        .update(cx, |s, cx| {
                            cx.notify();
                            s.jobs.iter().any(Job::active)
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    pub(super) fn pump(&mut self, cx: &mut Context<Self>) {
        let running = self
            .jobs
            .iter()
            .filter(|j| j.state == Status::Running)
            .count();
        let indices = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| job.state == Status::Queued && !job.paused())
            .take(3usize.saturating_sub(running))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        for index in indices {
            let job = &mut self.jobs[index];
            job.state = Status::Running;
            job.started = Instant::now();
            let progress = job.progress.clone();
            let ticket = progress.clone();
            progress.limit.store(self.limit, Relaxed);
            let task = job.task.clone();
            self.task(
                async move { task.run(&progress).await },
                move |s, result, cx| {
                    // Clearing history or forgetting a connection can shift other rows.
                    let Some(job) = s
                        .jobs
                        .iter_mut()
                        .find(|job| Arc::ptr_eq(&job.progress, &ticket))
                    else {
                        return;
                    };
                    job.state = match result {
                        Ok(()) => Status::Complete,
                        Err(e) if e.is::<crate::transfer::Cancelled>() => Status::Cancelled,
                        Err(e) if e.is::<Conflict>() => {
                            job.task.replace = Some(e.downcast::<Conflict>().unwrap().0);
                            Status::Conflict
                        }
                        Err(e) => Status::Failed(error_message(&e)),
                    };
                    s.pump(cx);
                    if !s.jobs.iter().any(|j| j.state == Status::Running) {
                        s.refresh_all(cx);
                    }
                },
                cx,
            );
        }
        let active = self.jobs.iter().filter(|j| j.active()).count();
        if self.quitting && active == 0 {
            cx.quit();
            return;
        }
        if let Some(tray) = &self.tray {
            tray.update(
                active,
                active > 0 && self.jobs.iter().filter(|j| j.active()).all(Job::paused),
                self.jobs
                    .iter()
                    .filter(|j| !j.active() && !j.done())
                    .count(),
            );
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
            return self.warn("Open two locations to transfer files", cx);
        };
        let items = pane.selection();
        if items.is_empty() {
            return self.warn("Select files or folders first", cx);
        }
        let count = items.len();
        let copy = move |s: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            s.notice = Some(("Preparing transfers…".into(), false));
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
            let count = quantity(count as u64, "item");
            let dest = self.panes[1 - self.active]
                .location
                .as_ref()
                .unwrap()
                .describe();
            Self::confirm(
                format!("Move {count}?"),
                (
                    "Each source file will be deleted after copying. Empty folders are removed when the whole move succeeds.",
                    format!("To  {dest}"),
                ),
                "Move",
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
            return self.warn("Choose a destination first", cx);
        };
        let paths = paths.to_vec();
        let show_hidden = self.settings.show_hidden;
        self.task(
            async move {
                let mut rows = vec![];
                for path in paths {
                    let name = path
                        .file_name()
                        .and_then(|v| v.to_str())
                        .context("Unsupported name")?;
                    let parent = path.parent().context("Select a folder or file")?.to_owned();
                    let meta = tokio::fs::symlink_metadata(&path).await?;
                    let item = Entry::local(name.into(), &meta)?;
                    rows.extend(
                        plan(
                            Location::Local(parent),
                            dest.clone(),
                            Some(vec![item]),
                            false,
                            show_hidden,
                        )
                        .await?,
                    );
                }
                Ok(rows)
            },
            |s, result, cx| match result {
                Ok(rows) => s.enqueue(rows, cx),
                Err(e) => s.error(e, cx),
            },
            cx,
        );
    }

    pub(super) fn toggle(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let all_paused = self.jobs.iter().filter(|v| v.active()).all(Job::paused);
        for (i, job) in self.jobs.iter_mut().enumerate() {
            if index.is_none_or(|v| v == i) && job.active() {
                job.set_paused(if index.is_some() {
                    !job.paused()
                } else {
                    !all_paused
                });
            }
        }
        self.pump(cx);
    }

    fn cancel(&mut self, i: usize, cx: &mut Context<Self>) {
        let job = &mut self.jobs[i];
        job.progress.cancelled.store(true, Relaxed);
        if job.state != Status::Running {
            job.state = Status::Cancelled
        }
        self.pump(cx);
    }

    pub(super) fn cancel_all(&mut self, cx: &mut Context<Self>) {
        for job in &mut self.jobs {
            if job.active() {
                job.progress.cancelled.store(true, Relaxed);
                if job.state == Status::Queued {
                    job.state = Status::Cancelled
                }
            }
        }
        self.pump(cx);
    }

    fn retry(&mut self, i: usize, replace: bool, cx: &mut Context<Self>) {
        let job = &mut self.jobs[i];
        if !replace {
            job.task.replace = None;
        }
        job.state = Status::Queued;
        job.progress = Arc::default();
        job.paused_at = None;
        self.start(cx);
    }

    fn keep_both(ticket: Arc<Progress>, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        Self::prompt(
            "Keep both files",
            "Destination filename",
            &alternate_name(name),
            "Transfer",
            w,
            cx,
            move |s, value, cx| {
                validate_name(&value)?;
                let i = s
                    .jobs
                    .iter()
                    .position(|j| Arc::ptr_eq(&j.progress, &ticket))
                    .context("The transfer was removed")?;
                ensure!(value != s.jobs[i].task.name, "Choose a different name");
                s.jobs[i].task.name = value;
                s.retry(i, false, cx);
                Ok(())
            },
        );
    }

    fn resolve(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let job = &self.jobs[i];
        let task = &job.task;
        let mut message = format!(
            "{}\nFrom  {}\nTo  {}",
            task.name,
            task.from.describe(),
            task.to.describe()
        );
        if let Some(version) = &task.version {
            message.push_str(&format!("\nVersion   {version}"));
        }
        if let Some(current) = &task.replace {
            message.push_str(&format!(
                "\n\nExisting file   {}\nIncoming file   {}",
                bytes(current.size),
                bytes(task.item.size)
            ));
        }
        let ticket = job.progress.clone();
        match &job.state {
            Status::Conflict => {
                let weak = cx.weak_entity();
                let name = task.name.clone();
                if task.move_source {
                    message.push_str("\n\nMoving removes the source after a successful copy.");
                }
                w.open_dialog(cx, move |d, w, _| {
                    let mut buttons = h_flex().gap_2().justify_end().pt_4();
                    for choice in ["Skip", "Keep both…", "Replace"] {
                        let weak = weak.clone();
                        let name = name.clone();
                        let ticket = ticket.clone();
                        buttons = buttons.child(
                            Button::new(choice)
                                .label(choice)
                                .when(choice == "Skip", |b| b.ghost())
                                .when(choice == "Replace", |b| b.danger())
                                .when(choice == "Keep both…", |b| b.primary())
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = weak.update(cx, |s, cx| {
                                        let Some(i) = s
                                            .jobs
                                            .iter()
                                            .position(|j| Arc::ptr_eq(&j.progress, &ticket))
                                        else {
                                            return;
                                        };
                                        match choice {
                                            "Skip" => {
                                                s.jobs[i].state = Status::Skipped;
                                                s.pump(cx);
                                            }
                                            "Replace" => s.retry(i, true, cx),
                                            _ => Self::keep_both(ticket.clone(), &name, w, cx),
                                        }
                                    });
                                }),
                        );
                    }
                    d.title("File already exists")
                        .width(px(520.))
                        .child(
                            div()
                                .id("conflict-details")
                                .max_h(w.viewport_size().height - px(254.))
                                .overflow_y_scroll()
                                .child(message.clone()),
                        )
                        .child(buttons)
                });
            }
            Status::Failed(e) => Self::confirm(
                "Transfer failed",
                ("", format!("{message}\n\n{e}")),
                "Retry",
                false,
                w,
                cx,
                move |s, _, cx| {
                    if let Some(i) = s
                        .jobs
                        .iter()
                        .position(|j| Arc::ptr_eq(&j.progress, &ticket))
                    {
                        s.retry(i, false, cx);
                    }
                },
            ),
            _ => (),
        }
    }

    fn job_row(&self, i: usize, compact: bool, width: Pixels, cx: &Context<Self>) -> Div {
        let job = &self.jobs[i];
        let transfer = &job.task;
        let size = transfer.item.size;
        let done = job.progress.bytes.load(Relaxed);
        let speed = job.speed();
        let pct = if job.state == Status::Complete {
            100.
        } else {
            // The final buffered part still needs a successful server response.
            (done as f32 * 100. / size.max(1) as f32).min(99.)
        };
        let paused = job.paused();
        let status = match &job.state {
            Status::Conflict => "File exists",
            Status::Failed(_) => "Failed",
            Status::Complete => "Complete",
            Status::Skipped => "Skipped",
            Status::Cancelled => "Cancelled",
            _ if job.progress.cancelled.load(Relaxed) => "Cancelling",
            _ if paused => "Paused",
            Status::Queued => "Queued",
            Status::Running if size > 0 && done >= size => "Finalizing",
            Status::Running => job.action(),
        };
        let alert = matches!(job.state, Status::Conflict | Status::Failed(_));
        let eta = if speed == 0 || done >= size {
            "—".into()
        } else {
            let secs = size.saturating_sub(done).div_ceil(speed);
            format!("{:02}:{:02}", secs / 60, secs % 60)
        };
        let progress_color = match job.state {
            Status::Complete => MINT,
            Status::Running if !paused => AMBER,
            _ => MUTED,
        };
        let route = format!(
            "From  {}\nTo  {}",
            transfer.from.describe(),
            transfer.to.describe()
        );
        h_flex()
            .h(px(41.))
            .w_full()
            .px_4()
            .gap_3()
            .text_size(px(13.))
            .text_color(rgb(SUB))
            .border_b_1()
            .border_color(rgb(0x2b2e33))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(browser::file_icon(&transfer.item))
                    .child(
                        text(transfer.name.clone())
                            .min_w_0()
                            .text_color(rgb(INK))
                            .text_size(px(14.))
                            .text_ellipsis_middle(),
                    ),
            )
            .child(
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
                        text(transfer.from.label().to_owned())
                            .min_w(px(40.))
                            .text_ellipsis_middle(),
                    )
                    .child(icon(I::ArrowRight).size(px(14.)).flex_shrink_0())
                    .child(
                        text(transfer.to.label().to_owned())
                            .min_w(px(40.))
                            .text_ellipsis_middle(),
                    ),
            )
            .child(
                h_flex()
                    .w(px(STATUS_WIDTH))
                    .gap_1()
                    .when(alert, |el| {
                        el.text_color(rgb(WARN)).child(icon(I::TriangleAlert))
                    })
                    .when(job.state == Status::Complete, |el| {
                        el.text_color(rgb(MINT)).child(icon(I::CircleCheck))
                    })
                    .when(job.state == Status::Running && !paused, |el| {
                        el.text_color(rgb(INK))
                    })
                    .child(text(status)),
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
                                    "Resolve"
                                } else {
                                    "Details"
                                })
                                .on_click(cx.listener(move |s, _, w, cx| s.resolve(i, w, cx))),
                        )
                    })
                    .when(!alert, |el| {
                        el.child(
                            div().flex_1().child(
                                ProgressBar::new(("progress", i))
                                    .accessibility_label(transfer.name.clone())
                                    .color(rgb(progress_color))
                                    .small()
                                    .value(pct),
                            ),
                        )
                        .child(
                            text(format!("{pct:.0}%"))
                                .w(px(39.))
                                .text_right()
                                .text_color(rgb(INK)),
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
            .child(
                h_flex()
                    .w(px(60.))
                    .justify_end()
                    .when(job.active(), |el| {
                        el.child(
                            tool(
                                ("pause", i),
                                if paused { I::Play } else { I::Pause },
                                if paused { "Resume" } else { "Pause" },
                            )
                            .on_click(cx.listener(move |s, _, _, cx| s.toggle(Some(i), cx))),
                        )
                    })
                    .when(!job.done(), |el| {
                        el.child(
                            tool(("cancel", i), I::X, "Cancel")
                                .on_click(cx.listener(move |s, _, _, cx| s.cancel(i, cx))),
                        )
                    })
                    .when(job.state == Status::Cancelled, |el| {
                        el.child(
                            tool(("retry", i), I::RotateCw, "Retry")
                                .on_click(cx.listener(move |s, _, _, cx| s.retry(i, false, cx))),
                        )
                    }),
            )
    }

    pub(super) fn queue(&self, compact: bool, short: bool, cx: &Context<Self>) -> impl IntoElement {
        let mut running = 0;
        let mut paused_count = 0;
        let mut queued = 0;
        let mut attention = 0;
        let mut conflicts = 0;
        let mut up = 0;
        let mut down = 0;
        let mut indices = vec![];
        for (i, j) in self.jobs.iter().enumerate() {
            if j.done() == self.history {
                indices.push(i)
            }
            match j.state {
                _ if j.active() && j.paused() => paused_count += 1,
                Status::Running => {
                    running += 1;
                    match j.action() {
                        "Uploading" => up += j.speed(),
                        "Downloading" => down += j.speed(),
                        _ => (),
                    }
                }
                Status::Queued => queued += 1,
                Status::Conflict => {
                    attention += 1;
                    conflicts += 1;
                }
                Status::Failed(_) => attention += 1,
                _ => (),
            }
        }
        let count = running + queued + paused_count + attention;
        let paused = running + queued == 0;
        let tabs = h_flex()
            .h(px(49.))
            .px_4()
            .flex_shrink_0()
            .gap_3()
            .text_size(px(13.))
            .child(
                TabBar::new("queue-tabs")
                    .underline()
                    .small()
                    .selected_index(usize::from(self.history))
                    .child(
                        Tab::new()
                            .prefix(icon(I::ArrowRightLeft))
                            .label(format!("Transfers ({count})")),
                    )
                    .child(Tab::new().label("History"))
                    .on_click(cx.listener(|s, index: &usize, _, cx| {
                        s.history = *index == 1;
                        s.collapsed = false;
                        cx.notify()
                    })),
            )
            .child(div().flex_1())
            .when(!self.history && conflicts > 1, |el| {
                el.child(
                    Button::new("skip-conflicts")
                        .small()
                        .ghost()
                        .label(format!("Skip {conflicts} conflicts"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            for job in &mut s.jobs {
                                if job.state == Status::Conflict {
                                    job.state = Status::Skipped;
                                }
                            }
                            s.pump(cx);
                        })),
                )
            })
            .when(self.history && !indices.is_empty(), |el| {
                el.child(
                    Button::new("clear-history")
                        .small()
                        .ghost()
                        .label("Clear history")
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.jobs.retain(|j| !j.done());
                            cx.notify();
                        })),
                )
            })
            .when(count > attention, |el| {
                el.child(
                    Button::new("pause-all")
                        .small()
                        .icon(if paused { I::Play } else { I::Pause })
                        .label(if paused { "Resume all" } else { "Pause all" })
                        .on_click(cx.listener(|s, _, _, cx| s.toggle(None, cx))),
                )
            })
            .child(
                tool(
                    "collapse",
                    if self.collapsed {
                        I::ChevronUp
                    } else {
                        I::ChevronDown
                    },
                    "Toggle transfer queue",
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.collapsed = !s.collapsed;
                    cx.notify()
                })),
            );
        let queue = v_flex()
            .flex_shrink_0()
            .bg(rgb(0x17191c))
            .border_t_1()
            .border_color(rgb(LINE))
            .child(tabs);
        if self.collapsed {
            return queue.h(px(50.));
        }
        if indices.is_empty() {
            let message = if self.history {
                "No completed transfers"
            } else if self.panes.iter().any(|pane| pane.location.is_none()) {
                "Open a location in each pane to transfer files."
            } else if self
                .panes
                .iter()
                .any(|pane| pane.location.as_ref().is_some_and(Location::is_root))
            {
                "Open a bucket to transfer files."
            } else {
                "Select files and press F5, or drag them to the other pane."
            };
            return queue.h(px(96.)).child(
                h_flex()
                    .flex_1()
                    .justify_center()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .text_color(rgb(MUTED))
                    .text_size(px(13.))
                    .child(message),
            );
        }
        let width = px(if compact { 120. } else { 155. });
        let head = h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .bg(rgb(HEADER))
            .border_y_1()
            .border_color(rgb(LINE))
            .text_size(px(12.))
            .text_color(rgb(SUB))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text("File name").flex_1())
            .child(text("Route").w(width))
            .child(text("Status").w(px(STATUS_WIDTH)))
            .child(text("Progress").w(width))
            .when(!compact, |el| {
                el.child(text("Speed").w(px(100.)).text_right())
                    .child(text("ETA").w(px(72.)).text_right())
            })
            .child(div().w(px(60.)));
        let foot = h_flex()
            .h(px(36.))
            .flex_shrink_0()
            .px_4()
            .gap_4()
            .bg(rgb(FOOTER))
            .border_t_1()
            .border_color(rgb(LINE))
            .text_size(px(12.))
            .text_color(rgb(SUB))
            .child(
                text(format!("{running} active"))
                    .text_color(rgb(INK))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(text(format!("{queued} queued")))
            .when(paused_count > 0, |el| {
                el.child(text(format!("{paused_count} paused")))
            })
            .when(attention > 0, |el| {
                el.child(
                    text(if attention == 1 {
                        "1 needs attention".into()
                    } else {
                        format!("{attention} need attention")
                    })
                    .text_color(rgb(WARN)),
                )
            })
            .child(div().flex_1())
            .child(text(format!("Upload  {}/s", bytes(up))))
            .child(text(format!("Download  {}/s", bytes(down))));
        let content = uniform_list(
            "transfer-list",
            indices.len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| s.job_row(indices[index], compact, width, cx))
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0();
        queue
            .h(px(if short { 200. } else { 323. }))
            .child(head)
            .child(content)
            .child(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::alternate_name;

    #[test]
    fn alternate_names_keep_extensions_and_hidden_file_prefixes() {
        assert_eq!(alternate_name("report.2.txt"), "report.2 (copy).txt");
        assert_eq!(alternate_name(".env"), ".env (copy)");
        assert_eq!(alternate_name("LICENSE"), "LICENSE (copy)");
    }
}
