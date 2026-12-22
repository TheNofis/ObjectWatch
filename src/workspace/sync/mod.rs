mod review;
use super::dialogs::check;
use super::*;
use objectwatch::transfer::plan;
use std::{cell::Cell, rc::Rc};
use tnengine::components::dialog::DialogButtonProps;

impl Workspace {
    pub(super) fn sync_jobs(&self, w: &mut Window, cx: &mut Context<Self>) {
        let colors = tokens(cx).colors;
        if self.comparing.is_some() {
            return;
        }
        let pairs = self.settings.sync_pairs.clone();
        let routes = pairs
            .iter()
            .map(|p| p.each_ref().map(|m| self.settings.describe(m)))
            .collect::<Vec<_>>();
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, w, _| {
            let mut list = v_flex().id("pairs").overflow_y_scroll().max_h(w.viewport_size().height - px(250.));
            if pairs.is_empty() {
                list = list.child(
                    div()
                        .py_2()
                        .text_color(colors.muted)
                        .child("Open two folders and choose Save this pair when comparing. Saved pairs run only when you start them."),
                );
            }
            for (i, pair) in pairs.iter().enumerate() {
                let [from, to] = routes[i].clone();
                let open = weak.clone();
                let forget = weak.clone();
                let pair = pair.clone();
                let remove = pair.clone();
                list = list.child(
                    h_flex()
                        .gap_3()
                        .py_2()
                        .border_b_1()
                        .border_color(colors.border)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(text(from).text_ellipsis_middle())
                                .child(text(format!("→  {to}")).text_ellipsis_middle().text_color(colors.muted)),
                        )
                        .child(Button::new(("open-pair", i)).small().label("Compare…").on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = open.update(cx, |s, cx| s.open_pair(pair.clone(), w, cx));
                        }))
                        .child(tool(("remove-pair", i), I::X, "Forget this pair").on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = forget.update(cx, |s, cx| {
                                let mut next = s.settings.clone();
                                next.sync_pairs.retain(|pair| pair != &remove);
                                s.save(next, cx);
                                s.sync_jobs(w, cx);
                            });
                        })),
                );
            }
            let weak = weak.clone();
            d.width(px(620.))
                .title("Sync jobs")
                .child(list)
                .child(
                    h_flex()
                        .pt_3()
                        .justify_end()
                        .child(Button::new("new-pair").primary().label("Compare current folders").on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = weak.update(cx, |s, cx| s.sync(w, cx));
                        })),
                )
        });
    }

    fn resolve_location(
        &self,
        mark: Bookmark,
        cx: &App,
    ) -> impl Future<Output = Result<Location>> + Send + use<> {
        let cached = match &mark {
            Bookmark::Remote { profile, .. } => self.remotes.get(profile).cloned(),
            _ => None,
        };
        let fresh = if cached.is_none()
            && let Bookmark::Remote { profile, .. } = &mark
        {
            self.settings
                .profiles
                .iter()
                .find(|p| &p.id == profile)
                .map(|p| (p.name.clone(), Self::prepare_remote(p.clone(), None, cx)))
        } else {
            None
        };
        async move {
            match mark {
                Bookmark::Local(p) => Ok(Location::Local(p)),
                Bookmark::Remote { bucket, prefix, .. } => {
                    let remote = match cached {
                        Some(r) => r,
                        None => {
                            let (name, connection) = fresh.context("Missing profile")?;
                            connection
                                .await
                                .with_context(|| format!("Connect to {name} first"))?
                        }
                    };
                    remote.location(Some((bucket, prefix)))
                }
            }
        }
    }

    fn open_pair(&mut self, [from, to]: [Bookmark; 2], w: &mut Window, cx: &mut Context<Self>) {
        let source = self.resolve_location(from, cx);
        let target = self.resolve_location(to, cx);
        self.load_dialog(
            "Opening saved folders…",
            async move { tokio::try_join!(source, target) },
            |s, (from, to), w, cx| {
                for (side, loc) in [(1, to), (0, from)] {
                    match loc {
                        Location::S3(r, b, p) => {
                            s.show_remote(Connection::S3(r), side, Some((b, p)), cx)
                        }
                        Location::Files(r, path) => s.show_remote(
                            Connection::Files(r),
                            side,
                            Some((String::new(), path)),
                            cx,
                        ),
                        loc => s.navigate(side, loc, cx),
                    }
                }
                s.sync(w, cx);
            },
            w,
            cx,
        )
    }

    pub(super) fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let colors = tokens(cx).colors;
        if let Some(task) = &self.comparing {
            task.abort();
            return;
        }
        let (Some(from), Some(to)) = (
            self.panes[self.active].location.clone(),
            self.panes[1 - self.active].location.clone(),
        ) else {
            return self.warn("Open a folder or bucket in each pane", cx);
        };
        if from.is_root() || to.is_root() || from.same_folder(&to) {
            return self.warn("Choose two separate folders or buckets", cx);
        }
        let weak = cx.weak_entity();
        let reverse = Rc::new(Cell::new(false));
        let save = Rc::new(Cell::new(false));
        let saved = self.settings.sync_pairs.clone();
        let hidden = self.settings.show_hidden;
        w.open_alert_dialog(cx, move |d, _, _| {
            let weak = weak.clone();
            let (from, to) = if reverse.get() { (to.clone(), from.clone()) } else { (from.clone(), to.clone()) };
            let pair = [from.bookmark(), to.bookmark()];
            let swapped = reverse.clone();
            let save = save.clone();
            let hint = if hidden { "Includes hidden local files." } else { "Skips hidden local files." };
            let body = v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            v_flex()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(text(format!("From   {}", from.describe())).text_ellipsis_middle())
                                .child(text(format!("To        {}", to.describe())).text_ellipsis_middle().text_color(colors.accent)),
                        )
                        .child(Button::new("swap-sync").label("Reverse").small().on_click(move |_, w, _| {
                            swapped.set(!swapped.get());
                            w.refresh()
                        })),
                )
                .child(div().text_size(px(13.)).text_color(colors.muted).child(format!(
                    "Compares whole folders, ignoring filters. {hint} Reading equal-size files may incur download costs. No deletions."
                )))
                .when(!saved.contains(&pair), |el| el.child(check("save-sync", "Save this pair for manual sync", &save)));
            d.confirm()
                .width(px(590.))
                .title("Compare folders")
                .child(body)
                .button_props(DialogButtonProps::default().ok_text("Compare"))
                .on_ok(move |_, w, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        if save.get() && !s.settings.sync_pairs.contains(&pair) {
                            let mut next = s.settings.clone();
                            next.sync_pairs.push(pair.clone());
                            if !s.save(next, cx) {
                                return;
                            }
                        }
                        let task = tokio::spawn(plan(from.clone(), to.clone(), None, false, hidden));
                        s.comparing = Some(task.abort_handle());
                        s.notice = Some(("Comparing folders…".into(), false));
                        cx.notify();
                        cx.spawn_in(w, async move |this, cx| {
                            let result = task.await;
                            let _ = this.update_in(cx, |s, w, cx| {
                                s.comparing = None;
                                s.notice = None;
                                match result {
                                    Err(e) if e.is_cancelled() => s.notice = Some(("Comparison cancelled".into(), false)),
                                    Err(e) => s.error(e, cx),
                                    Ok(Err(e)) => s.error(e, cx),
                                    Ok(Ok(files)) if files.is_empty() => s.notice = Some(("Folders are up to date".into(), false)),
                                    Ok(Ok(files)) => Self::review(files, w, cx),
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    });
                    true
                })
        });
    }
}
