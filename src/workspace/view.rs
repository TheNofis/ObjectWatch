use super::*;

impl Workspace {
    fn toolbar(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let source = &self.panes[self.active];
        let dest = &self.panes[1 - self.active];
        let label = match (&source.location, &dest.location) {
            (Some(Location::Local(_)), Some(Location::S3(..) | Location::Files(..))) => {
                tr(cx, "ow-upload")
            }
            (Some(Location::S3(..) | Location::Files(..)), Some(Location::Local(_))) => {
                tr(cx, "ow-download")
            }
            _ => tr(cx, "ow-copy"),
        };
        let destination = dest
            .location
            .as_ref()
            .filter(|l| !l.is_root())
            .map(Location::describe);
        let show_destination = !compact && destination.is_some();
        let can_copy = !source.selected.is_empty()
            && source.location.as_ref().is_some_and(|l| !l.is_root())
            && destination.is_some();
        let share = matches!(source.location, Some(Location::S3(..)))
            && source.selected.len() == 1
            && source.rows[*source.selected.first().unwrap()].kind == Kind::File;
        TitleBar::new()
            .on_close_window(cx.listener(|s, _, w, cx| {
                if s.should_close(w, cx) {
                    w.remove_window()
                }
            }))
            .h(px(54.))
            .bg(colors.surface)
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .flex_1()
                    .pr_2()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .w(px(if compact { 166. } else { 206. }))
                            .gap(px(if compact { 4. } else { 8. }))
                            .pl_1()
                            .child(icon(I::Package).size(px(20.)).text_color(colors.accent))
                            .child(
                                text("ObjectWatch")
                                    .flex_1()
                                    .text_size(px(if compact { 15. } else { 17. }))
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(
                                tool("sidebar", I::PanelLeft, tr(cx, "ow-sidebar"))
                                    .text_color(colors.muted)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.sidebar = !s.sidebar;
                                        cx.notify()
                                    })),
                            ),
                    )
                    .child(
                        Button::new("copy")
                            .primary()
                            .font_weight(FontWeight::SEMIBOLD)
                            .icon(if self.active == 0 {
                                I::ArrowRight
                            } else {
                                I::ArrowLeft
                            })
                            .label(label.clone())
                            .disabled(!can_copy)
                            .when_some(destination.as_ref(), |button, path| {
                                button.accessibility_label(format!(
                                    "{label} {} {path}",
                                    tr(cx, "ow-to")
                                ))
                            })
                            .tooltip(
                                destination.unwrap_or_else(|| tr(cx, "ow-destination").to_string()),
                            )
                            .on_click(cx.listener(|s, _, w, cx| s.copy_selection(false, w, cx))),
                    )
                    .when(show_destination, |el| {
                        el.child(text(tr(cx, "ow-to")).text_color(colors.muted))
                            .child(
                                text(dest.label(catalog(cx)))
                                    .max_w(px(220.))
                                    .text_ellipsis_middle(),
                            )
                    })
                    .child(div().w(px(1.)).h(px(20.)).mx_1().bg(colors.border))
                    .child(
                        Button::new("new")
                            .ghost()
                            .icon(I::FolderPlus)
                            .label(if source.location.as_ref().is_some_and(Location::is_root) {
                                tr(cx, "ow-bucket")
                            } else {
                                tr(cx, "ow-folder")
                            })
                            .disabled(source.location.is_none())
                            .on_click(cx.listener(|s, _, w, cx| s.create(w, cx))),
                    )
                    .child(
                        Button::new("share")
                            .ghost()
                            .icon(I::Link)
                            .label(tr(cx, "ow-share"))
                            .disabled(!share)
                            .on_click(cx.listener(|s, _, w, cx| s.share(w, cx))),
                    )
                    .child(
                        Button::new("sync")
                            .ghost()
                            .disabled(
                                self.comparing.is_none()
                                    && (source.editor.is_some() || dest.editor.is_some()),
                            )
                            .icon(if self.comparing.is_some() {
                                I::X
                            } else {
                                I::RefreshCw
                            })
                            .label(if self.comparing.is_some() {
                                tr(cx, "ow-cancel-compare")
                            } else {
                                tr(cx, "ow-sync")
                            })
                            .on_click(cx.listener(|s, _, w, cx| s.sync(w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        tool("actions", I::Ellipsis, tr(cx, "ow-actions"))
                            .on_click(cx.listener(|s, _, w, cx| s.actions(w, cx))),
                    ),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let compact = window.viewport_size().width < px(1150.);
        let split = self.split.read(cx).sizes();
        let narrow = [0, 1].map(|side| split.get(side).is_none_or(|width| *width < px(460.)));
        let narrow_queue = split.iter().copied().sum::<Pixels>() < px(920.);
        let queue = self.queue(narrow_queue, cx);
        let (open_queue, closed_queue) = if self.collapsed {
            (None, Some(queue))
        } else {
            (Some(queue), None)
        };
        let empty_queue = self.transfers.ids(self.history).len() == 0;
        let (min_queue, default_queue) = if empty_queue {
            (px(96.), px(96.))
        } else {
            (px(160.), px(323.))
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .when(self.focus.is_focused(window), |el| {
                el.key_context("FilePanes")
            })
            .bg(colors.background)
            .text_color(colors.text)
            .text_size(tokens(cx).body)
            .on_key_down(cx.listener(Self::key))
            .child(self.toolbar(compact, cx))
            .when_some(self.deleting.clone(), |el, stop| {
                let stopping = stop.load(Relaxed);
                el.child(
                    h_flex()
                        .px_4()
                        .py_1()
                        .gap_3()
                        .bg(colors.surface)
                        .child(text(if stopping {
                            tr(cx, "ow-stopping")
                        } else {
                            tr(cx, "ow-deleting")
                        }))
                        .child(
                            Button::new("stop-delete")
                                .small()
                                .label(tr(cx, "ow-stop"))
                                .disabled(stopping)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    stop.store(true, Relaxed);
                                    cx.notify()
                                })),
                        ),
                )
            })
            .when_some(
                self.settings_error
                    .clone()
                    .map(|e| (e, true))
                    .or(self.notice.clone()),
                |el, (msg, error)| {
                    el.child(
                        h_flex()
                            .px_4()
                            .gap_3()
                            .py_1()
                            .bg(colors.surface.blend(
                                if error { colors.danger } else { colors.success }.opacity(0.12),
                            ))
                            .text_color(if error { colors.danger } else { colors.success })
                            .child(icon(if error { I::TriangleAlert } else { I::Check }))
                            .child(
                                div()
                                    .id("notice-copy")
                                    .flex_1()
                                    .min_w_0()
                                    .max_h(px(66.))
                                    .overflow_y_scroll()
                                    .text_size(px(13.))
                                    .child(msg),
                            )
                            .child(tool("dismiss", I::X, tr(cx, "ow-dismiss")).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.notice = None;
                                    cx.notify()
                                }),
                            )),
                    )
                },
            )
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("workspace-columns")
                        .child(
                            resizable_panel()
                                .visible(self.sidebar)
                                .size(px(226.))
                                .size_range(px(160.)..px(if compact { 240. } else { 400. }))
                                .fixed()
                                .child(self.sidebar(cx)),
                        )
                        .child(
                            resizable_panel().child(
                                v_flex()
                                    .size_full()
                                    .child(
                                        div().flex_1().min_h_0().child(
                                            // A new id drops the measured height of the other queue view.
                                            v_resizable((
                                                "workspace-rows",
                                                usize::from(empty_queue),
                                            ))
                                            .on_resize(cx.listener(
                                                |s, rows: &Entity<ResizableState>, _, cx| {
                                                    if let Some(height) =
                                                        rows.read(cx).sizes().get(1)
                                                    {
                                                        s.queue_height = Some(*height);
                                                    }
                                                },
                                            ))
                                            .child(
                                                h_resizable("workspace-panes")
                                                    .with_state(&self.split)
                                                    .children([0, 1].map(|side| {
                                                        resizable_panel()
                                                            .size_range(px(240.)..Pixels::MAX)
                                                            .child(self.pane(
                                                                side,
                                                                narrow[side],
                                                                cx,
                                                            ))
                                                    })),
                                            )
                                            .when_some(open_queue, |el, queue| {
                                                el.child(
                                                    resizable_panel()
                                                        .size(
                                                            self.queue_height
                                                                .unwrap_or(default_queue),
                                                        )
                                                        .size_range(
                                                            min_queue
                                                                ..window.viewport_size().height
                                                                    - px(360.),
                                                        )
                                                        .fixed()
                                                        .child(queue),
                                                )
                                            }),
                                        ),
                                    )
                                    .children(closed_queue),
                            ),
                        ),
                ),
            )
    }
}
