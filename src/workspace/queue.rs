use super::*;
use crate::{plan::plan, storage::file_time};
use gpui_component::{dialog::DialogButtonProps, progress::Progress as ProgressBar};

#[derive(PartialEq)]
enum Status {
    Queued,
    Running,
    Conflict,
    Failed(String),
    Complete,
    Cancelled,
}

pub(super) struct Job {
    task: Transfer,
    state: Status,
    pub(super) progress: Arc<Progress>,
    started: Instant,
}

impl Job {
    fn done(&self) -> bool {
        matches!(self.state, Status::Complete | Status::Cancelled)
    }
    fn paused(&self) -> bool {
        self.progress.paused.load(Relaxed)
    }
    pub(super) fn active(&self) -> bool {
        matches!(self.state, Status::Queued | Status::Running)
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
            (Location::Local(_), Location::S3(..)) => "Uploading",
            (Location::S3(..), Location::Local(_)) => "Downloading",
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
        self.jobs.extend(files.into_iter().map(|task| Job {
            task,
            state: Status::Queued,
            progress: Arc::default(),
            started: Instant::now(),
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

    fn pump(&mut self, cx: &mut Context<Self>) {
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
            progress.limit.store(self.limit, Relaxed);
            let task = job.task.clone();
            self.task(
                async move { task.run(&progress).await },
                move |s, result, cx| {
                    let job = &mut s.jobs[index];
                    job.state = match result {
                        Ok(()) => Status::Complete,
                        Err(_) if job.progress.cancelled.load(Relaxed) => Status::Cancelled,
                        Err(e) if e.is::<Conflict>() => Status::Conflict,
                        Err(e) => Status::Failed(format!("{e:#}")),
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
                self.jobs.iter().filter(|j| j.active()).all(Job::paused),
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
            return self.error("Open two locations to transfer files", cx);
        };
        let items = pane.selection();
        if items.is_empty() {
            return self.error("Select files or folders first", cx);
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
            let dest = self.panes[1 - self.active]
                .location
                .as_ref()
                .unwrap()
                .describe();
            Self::confirm(
                "Move selected files?",
                format!(
                    "Move {count} items to {dest}? Each source file will be deleted after copying. Folder containers are kept."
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
            return self.error("Choose a destination first", cx);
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
                    ensure!(
                        meta.is_dir() || meta.is_file(),
                        "Cannot transfer symbolic links"
                    );
                    let item = Entry {
                        name: name.into(),
                        kind: if meta.is_file() {
                            Kind::File
                        } else {
                            Kind::Folder
                        },
                        size: meta.len(),
                        modified: file_time(&meta),
                        etag: None,
                    };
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

    pub(super) fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (
            self.panes[self.active].location.clone(),
            self.panes[1 - self.active].location.clone(),
        ) else {
            return self.error("Open the source and destination first", cx);
        };
        if from.is_root() || to.is_root() {
            return self.error("Open a folder or bucket in each pane", cx);
        }
        let label = format!(
            "From  {}\nTo  {}\n\nCompare all files and subfolders. Equal-size files are read to verify their contents. This can incur download costs. Destination-only files stay in place.",
            from.describe(),
            to.describe()
        );
        Self::confirm(
            "Compare folders?",
            label,
            "Compare",
            false,
            w,
            cx,
            move |s, w, cx| {
                let task = tokio::spawn(plan(
                    from.clone(),
                    to.clone(),
                    None,
                    false,
                    s.settings.show_hidden,
                ));
                s.notice = Some(("Comparing folders…".into(), false));
                cx.notify();
                cx.spawn_in(w, async move |this, cx| {
                    let result = task.await.unwrap_or_else(|e| Err(e.into()));
                    let _ = this.update_in(cx, |s, w, cx| {
                        s.notice = None;
                        match result {
                            Err(e) => s.error(e, cx),
                            Ok(files) if files.is_empty() => {
                                s.notice = Some(("Folders are up to date".into(), false));
                            }
                            Ok(files) => s.review(files, w, cx),
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
        );
    }

    fn review(&self, files: Vec<Transfer>, w: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let replacements = files.iter().filter(|v| v.replace).count();
        w.open_alert_dialog(cx, move |d, _, _| {
            let weak = weak.clone();
            let mut list = v_flex().id("changes").overflow_y_scroll().max_h(px(320.));
            for t in &files {
                list = list.child(
                    h_flex()
                        .gap_3()
                        .py_1()
                        .child(
                            text(if t.replace { "Replace" } else { "Add" })
                                .text_color(rgb(if t.replace { WARN } else { AMBER }))
                                .w(px(70.)),
                        )
                        .child(
                            text(format!(
                                "{} / {}",
                                t.to.describe().trim_end_matches('/'),
                                t.name
                            ))
                            .flex_1()
                            .text_ellipsis_start(),
                        )
                        .child(text(bytes(t.item.size))),
                );
            }
            let tasks = files.clone();
            d.confirm()
                .width(px(640.))
                .title("Review changes")
                .description(format!(
                    "{} additions, {replacements} replacements, no deletions",
                    files.len() - replacements
                ))
                .child(list)
                .button_props(DialogButtonProps::default().ok_text("Apply changes"))
                .on_ok(move |_, _, cx| {
                    let _ = weak.update(cx, |s, cx| s.enqueue(tasks.clone(), cx));
                    true
                })
        });
    }

    pub(super) fn toggle(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let all_paused = self.jobs.iter().filter(|v| v.active()).all(Job::paused);
        for (i, job) in self.jobs.iter().enumerate() {
            if index.is_none_or(|v| v == i) && job.active() {
                job.progress.paused.store(
                    if index.is_some() {
                        !job.paused()
                    } else {
                        !all_paused
                    },
                    Relaxed,
                );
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
        job.task.replace = replace;
        job.state = Status::Queued;
        job.progress = Arc::default();
        self.start(cx);
    }

    fn resolve(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let job = &self.jobs[i];
        let task = &job.task;
        let message = format!(
            "{}\nFrom  {}\nTo  {}",
            task.name,
            task.from.describe(),
            task.to.describe()
        );
        match &job.state {
            Status::Conflict => Self::confirm(
                "Replace existing file?",
                message,
                "Replace",
                true,
                w,
                cx,
                move |s, _, cx| s.retry(i, true, cx),
            ),
            Status::Failed(e) => Self::confirm(
                "Transfer failed",
                format!("{message}\n\n{e}"),
                "Retry",
                false,
                w,
                cx,
                move |s, _, cx| s.retry(i, false, cx),
            ),
            _ => (),
        }
    }

    fn job_row(&self, i: usize, compact: bool, cx: &Context<Self>) -> Div {
        let job = &self.jobs[i];
        let transfer = &job.task;
        let size = transfer.item.size;
        let done = job.progress.bytes.load(Relaxed);
        let speed = job.speed();
        let pct = if job.state == Status::Complete {
            100.
        } else {
            done as f32 * 100. / size.max(1) as f32
        };
        let paused = job.paused();
        let status = match &job.state {
            Status::Conflict => "File exists",
            Status::Failed(_) => "Failed",
            Status::Complete => "Complete",
            Status::Cancelled => "Cancelled",
            _ if job.progress.cancelled.load(Relaxed) => "Cancelling",
            _ if paused => "Paused",
            Status::Queued => "Queued",
            Status::Running => job.action(),
        };
        let alert = matches!(job.state, Status::Conflict | Status::Failed(_));
        let eta = if speed == 0 {
            "—".into()
        } else {
            let secs = size.saturating_sub(done).div_ceil(speed);
            format!("{:02}:{:02}", secs / 60, secs % 60)
        };
        let width = if compact { 106. } else { 155. };
        let route = format!("{} → {}", transfer.from.label(), transfer.to.label());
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
                            .text_color(rgb(INK))
                            .text_size(px(14.))
                            .text_ellipsis_middle(),
                    ),
            )
            .child(text(route).w(px(width)))
            .child(
                h_flex()
                    .w(px(if compact { 96. } else { 135. }))
                    .gap_1()
                    .when(alert, |el| {
                        el.text_color(rgb(WARN)).child(icon(I::TriangleAlert))
                    })
                    .child(text(status)),
            )
            .child(
                h_flex()
                    .w(px(width))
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
                                    .color(rgb(AMBER))
                                    .small()
                                    .value(pct),
                            ),
                        )
                        .child(text(format!("{pct:.0}%")).w(px(39.)).text_right())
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
        let mut queued = 0;
        let mut attention = 0;
        let mut up = 0;
        let mut down = 0;
        let mut indices = vec![];
        for (i, j) in self.jobs.iter().enumerate() {
            if j.done() == self.history {
                indices.push(i)
            }
            match j.state {
                Status::Running => {
                    running += 1;
                    match j.action() {
                        "Uploading" => up += j.speed(),
                        "Downloading" => down += j.speed(),
                        _ => (),
                    }
                }
                Status::Queued => queued += 1,
                Status::Failed(_) | Status::Conflict => attention += 1,
                _ => (),
            }
        }
        let count = running + queued + attention;
        let paused = self.jobs.iter().filter(|j| j.active()).all(Job::paused);
        let width = if compact { 106. } else { 155. };
        let tabs = h_flex()
            .h(px(49.))
            .px_4()
            .flex_shrink_0()
            .gap_3()
            .text_size(px(13.))
            .child(
                Button::new("transfers")
                    .ghost()
                    .small()
                    .icon(I::ArrowRightLeft)
                    .label(format!("Transfers   {count}"))
                    .when(!self.history, |el| el.text_color(rgb(AMBER)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.history = false;
                        s.collapsed = false;
                        cx.notify()
                    })),
            )
            .child(
                Button::new("history")
                    .ghost()
                    .small()
                    .label("History")
                    .when(self.history, |el| el.text_color(rgb(AMBER)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.history = true;
                        s.collapsed = false;
                        cx.notify()
                    })),
            )
            .child(div().flex_1())
            .when(running + queued > 0, |el| {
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
        let head = h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .px_4()
            .gap_3()
            .bg(rgb(0x202327))
            .border_y_1()
            .border_color(rgb(LINE))
            .text_size(px(12.))
            .text_color(rgb(SUB))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text("File name").flex_1())
            .child(text("Route").w(px(width)))
            .child(text("Status").w(px(if compact { 96. } else { 135. })))
            .child(text("Progress").w(px(width)))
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
            .bg(rgb(0x1b1e22))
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
            .when(attention > 0, |el| {
                el.child(text(format!("{attention} need attention")).text_color(rgb(WARN)))
            })
            .child(div().flex_1())
            .child(text(format!("Upload  {}/s", bytes(up))))
            .child(text(format!("Download  {}/s", bytes(down))));
        let height = if self.collapsed {
            50.
        } else if indices.is_empty() {
            164.
        } else if short {
            200.
        } else {
            323.
        };
        v_flex()
            .h(px(height))
            .flex_shrink_0()
            .bg(rgb(0x17191c))
            .border_t_1()
            .border_color(rgb(LINE))
            .child(tabs)
            .when(!self.collapsed, |el| {
                let content = if indices.is_empty() {
                    h_flex()
                        .flex_1()
                        .justify_center()
                        .text_color(rgb(MUTED))
                        .text_size(px(13.))
                        .child(if self.history {
                            "No completed transfers"
                        } else {
                            "Select files above or drop them into a destination folder"
                        })
                        .into_any_element()
                } else {
                    uniform_list(
                        "transfer-list",
                        indices.len(),
                        cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|index| s.job_row(indices[index], compact, cx))
                                .collect()
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .into_any_element()
                };
                el.child(head).child(content).child(foot)
            })
    }
}
