use super::*;

impl Workspace {
    pub(in crate::workspace) fn confirm_editor_quit(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        for side in 0..2 {
            if let Some(index) = self.panes[side]
                .pages
                .iter()
                .position(|p| p.editor.as_ref().is_some_and(|doc| doc.dirty))
            {
                w.activate_window();
                return self.confirm_editor_close(side, index, true, w, cx);
            }
        }
        false
    }

    pub(in crate::workspace) fn confirm_editor_close(
        &mut self,
        side: usize,
        index: usize,
        quit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let page = &self.panes[side].pages[index];
        let Some(doc) = &page.editor else {
            return false;
        };
        if doc.saving {
            self.warn(tr(cx, "ow-wait-save").to_string(), cx);
            return true;
        }
        if !doc.dirty {
            return false;
        }
        if page.loading.is_some() {
            self.warn(tr(cx, "ow-wait-reload").to_string(), cx);
            return true;
        }
        if w.has_active_dialog(cx) {
            return true;
        }
        let path = doc.path();
        let revision = page.revision;
        self.select_tab(side, index, false, w, cx);
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |dialog, _, cx| {
            let discard = weak.clone();
            let save = weak.clone();
            dialog
                .width(px(470.))
                .title(tr(cx, "ow-save-question"))
                .child(
                    div()
                        .id("unsaved-path")
                        .max_h(px(100.))
                        .overflow_y_scroll()
                        .child(path.clone()),
                )
                .child(
                    h_flex()
                        .pt_3()
                        .gap_2()
                        .child(
                            Button::new("cancel")
                                .label(tr(cx, "tn-cancel"))
                                .on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("discard")
                                .danger()
                                .label(tr(cx, "ow-discard"))
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = discard.update(cx, |s, cx| {
                                        if s.panes[side].index != index
                                            || s.panes[side].revision != revision
                                        {
                                            return;
                                        }
                                        s.panes[side].editor.as_mut().unwrap().dirty = false;
                                        s.select_tab(side, index, true, w, cx);
                                        if quit {
                                            s.quit(w, cx);
                                        }
                                    });
                                }),
                        )
                        .child(
                            Button::new("save")
                                .primary()
                                .label(tr(cx, "ow-save"))
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = save.update(cx, |s, cx| {
                                        if s.panes[side].revision != revision {
                                            return;
                                        }
                                        let after = if quit {
                                            AfterSave::Quit
                                        } else {
                                            AfterSave::Close
                                        };
                                        s.save_editor(side, after, w, cx);
                                    });
                                }),
                        ),
                )
        });
        true
    }
}
