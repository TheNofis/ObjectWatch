use super::*;

impl Workspace {
    pub(in crate::workspace) fn choose_local(
        &self,
        side: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await.unwrap_or_else(|e| Err(e.into()));
            let _ = this.update(cx, |s, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        s.navigate(side, Location::Local(path), cx)
                    }
                }
                Ok(None) => (),
                Err(e) => s.error(e, cx),
            });
        })
        .detach()
    }

    pub(in crate::workspace) fn address(
        &self,
        side: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(loc) = self.panes[side].location.clone() else {
            return;
        };
        let (label, value) = match &loc {
            Location::Local(p) => ("Absolute folder path", p.display().to_string()),
            Location::Files(_, path) => ("Absolute server path", path.clone()),
            Location::S3(_, b, p) => ("Bucket and prefix or S3 URI", format!("{b}/{p}")),
        };
        Self::prompt(
            "Go to folder",
            label,
            &value,
            "Open",
            w,
            cx,
            move |s, value, cx| {
                let next = match &loc {
                    Location::Local(_) => {
                        let path = PathBuf::from(value);
                        ensure!(path.is_absolute(), "Enter an absolute path");
                        Location::Local(path)
                    }
                    Location::Files(r, _) => {
                        Location::Files(r.clone(), objectwatch::model::server_folder(&value)?)
                    }
                    Location::S3(r, ..) => {
                        let mut loc = Location::S3(r.clone(), String::new(), String::new());
                        for name in value
                            .strip_prefix("s3://")
                            .unwrap_or(&value)
                            .trim_end_matches('/')
                            .split('/')
                            .filter(|v| !v.is_empty())
                        {
                            loc = loc.child(name)?;
                        }
                        loc
                    }
                };
                s.navigate(side, next, cx);
                Ok(())
            },
        );
    }

    pub(in crate::workspace) fn recent(&self, w: &mut Window, cx: &mut Context<Self>) {
        let recent = self.recent.clone();
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, w, _| {
            let mut list = v_flex()
                .id("recent-list")
                .overflow_y_scroll()
                .max_h(w.viewport_size().height - px(200.))
                .gap_1();
            for (i, loc) in recent.iter().enumerate() {
                let weak = weak.clone();
                let loc = loc.clone();
                list = list.child(
                    Button::new(("place", i))
                        .ghost()
                        .child(text(loc.describe()).text_ellipsis_middle())
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = weak.update(cx, |s, cx| s.navigate(s.active, loc.clone(), cx));
                        }),
                );
            }
            d.title("Recent locations").width(px(560.)).child(list)
        });
    }

    pub(in crate::workspace) fn preferences(&self, w: &mut Window, cx: &mut Context<Self>) {
        let colors = tokens(cx).colors;
        let hidden = Rc::new(Cell::new(self.settings.show_hidden));
        let limit = input(
            &(self.settings.speed_limit / 1000).to_string(),
            "0",
            false,
            w,
            cx,
        );
        let weak = cx.weak_entity();
        let error = Rc::new(Cell::new(false));
        w.open_alert_dialog(cx, move |d, _, _| {
            let weak = weak.clone();
            let hidden = hidden.clone();
            let limit = limit.clone();
            let error = error.clone();
            d.confirm()
                .title("Settings")
                .child(check("hidden", "Show hidden local files", &hidden))
                .child(field(
                    "Speed per transfer in KB/s · 0 for unlimited",
                    &limit,
                ))
                .when(error.get(), |el| {
                    el.child(text("Enter a non-negative whole number").text_color(colors.danger))
                })
                .button_props(DialogButtonProps::default().ok_text("Save"))
                .on_ok(move |_, w, cx| {
                    let Some(rate) = limit
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .and_then(|v| v.checked_mul(1000))
                    else {
                        error.set(true);
                        w.refresh();
                        return false;
                    };
                    let _ = weak.update(cx, |s, cx| {
                        let mut next = s.settings.clone();
                        next.show_hidden = hidden.get();
                        next.speed_limit = rate;
                        if s.save(next, cx) {
                            s.transfers.set_limit(rate);
                            s.refresh_all(cx);
                        }
                    });
                    true
                })
        });
    }
}
