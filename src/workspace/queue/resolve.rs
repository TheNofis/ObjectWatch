use super::*;

fn alternate_name(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} (copy).{ext}"),
        _ => format!("{name} (copy)"),
    }
}

impl Workspace {
    pub(super) fn retry(&mut self, id: usize, choice: Retry, cx: &mut Context<Self>) {
        match self.transfers.retry(id, choice) {
            Ok(()) => self.start(cx),
            Err(err) => self.error(err, cx),
        }
    }

    fn keep_both(id: usize, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        Self::prompt(
            tr(cx, "ow-keep"),
            tr(cx, "ow-destination-name"),
            &alternate_name(name),
            tr(cx, "ow-transfer"),
            w,
            cx,
            move |s, value, cx| {
                s.transfers.retry(id, Retry::KeepBoth(value))?;
                s.start(cx);
                Ok(())
            },
        );
    }

    pub(super) fn resolve(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.transfers.job(i, self.history) else {
            return;
        };
        let task = &job.task;
        let mut message = format!(
            "{}\n{}  {}\n{}  {}",
            task.name,
            tr(cx, "ow-from"),
            task.from.describe(),
            tr(cx, "ow-target"),
            task.to.describe()
        );
        if let Some(version) = &task.version {
            message.push_str(&format!("\n{}   {version}", tr(cx, "ow-version")));
        }
        if let Some(current) = &task.replace {
            message.push_str(&format!(
                "\n\n{}   {}\n{}   {}",
                tr(cx, "ow-existing"),
                bytes(current.size),
                tr(cx, "ow-incoming"),
                bytes(task.item.size)
            ));
        }
        match &job.state {
            Status::Conflict => {
                let weak = cx.weak_entity();
                let name = task.name.clone();
                if task.move_source {
                    message.push_str("\n\n");
                    message.push_str(&tr(cx, "ow-move-warning"));
                }
                w.open_dialog(cx, move |d, w, cx| {
                    let mut buttons = h_flex().gap_2().justify_end().pt_4();
                    for (choice, label) in [
                        ("Skip", tr(cx, "ow-skip-one")),
                        ("Keep both…", tr(cx, "ow-both")),
                        ("Replace", tr(cx, "ow-replace")),
                    ] {
                        let weak = weak.clone();
                        let name = name.clone();
                        buttons = buttons.child(
                            Button::new(choice)
                                .label(label)
                                .when(choice == "Skip", |b| b.ghost())
                                .when(choice == "Replace", |b| b.danger())
                                .when(choice == "Keep both…", |b| b.primary())
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = weak.update(cx, |s, cx| match choice {
                                        "Skip" => {
                                            s.transfers.skip(Some(i));
                                            s.pump(cx);
                                        }
                                        "Replace" => s.retry(i, Retry::Replace, cx),
                                        _ => Self::keep_both(i, &name, w, cx),
                                    });
                                }),
                        );
                    }
                    d.title(tr(cx, "ow-conflict"))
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
                tr(cx, "ow-transfer-failed"),
                ("", format!("{message}\n\n{e}")),
                tr(cx, "ow-retry"),
                false,
                w,
                cx,
                move |s, _, cx| s.retry(i, Retry::Restart, cx),
            ),
            Status::Incomplete(e) => Self::confirm(
                tr(cx, "ow-move-incomplete"),
                ("", format!("{message}\n\n{e}")),
                if self.history {
                    tr(cx, "tn-close")
                } else {
                    tr(cx, "ow-dismiss")
                },
                false,
                w,
                cx,
                move |s, _, cx| {
                    s.transfers.acknowledge(i);
                    s.pump(cx);
                },
            ),
            _ => (),
        }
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
