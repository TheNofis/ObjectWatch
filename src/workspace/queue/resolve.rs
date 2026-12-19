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
            "Keep both files",
            "Destination filename",
            &alternate_name(name),
            "Transfer",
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
                        buttons = buttons.child(
                            Button::new(choice)
                                .label(choice)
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
                move |s, _, cx| s.retry(i, Retry::Restart, cx),
            ),
            Status::Incomplete(e) => Self::confirm(
                "Move incomplete",
                ("", format!("{message}\n\n{e}")),
                if self.history { "Close" } else { "Dismiss" },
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
