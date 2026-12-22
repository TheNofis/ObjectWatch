use super::*;
use tnengine::components::input::{Editor, GutterStyle};
use tnengine::components::tooltip::Tooltip;

impl Workspace {
    pub(in crate::workspace) fn editor_view(
        &self,
        side: usize,
        doc: &Document,
        compact: bool,
        cx: &Context<Self>,
    ) -> Div {
        let pane = &self.panes[side];
        let loading = pane.loading.is_some();
        let busy = loading || doc.saving;
        let wrap = doc.buffer.as_ref().is_some_and(|b| b.wrap);
        let path = doc.path();
        let (symbol, folder) = match &doc.location {
            Location::Local(dir) => (I::HardDrive, browser::path::local_path(dir)),
            Location::Files(..) => (I::Cloud, doc.location.describe()),
            Location::S3(..) => (I::Cylinder, doc.location.describe()),
        };
        let label = format!("{} / {}", folder.trim_end_matches('/'), doc.item.name);
        let file_name = label.len() - doc.item.name.len()..label.len();
        let mut view =
            v_flex().flex_1().min_h_0().child(
                h_flex()
                    .h(px(52.))
                    .px_2()
                    .gap_1()
                    .flex_shrink_0()
                    .text_color(rgb(SUB))
                    .bg(rgb(PANEL))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .when(self.active == side, |el| {
                        el.border_b_2().border_color(rgb(AMBER))
                    })
                    .child(
                        h_flex()
                            .id(("editor-path", side))
                            .flex_1()
                            .min_w_0()
                            .pl_1()
                            .gap_2()
                            .tooltip(move |w, cx| {
                                Tooltip::new(path.clone()).max_w(px(520.)).build(w, cx)
                            })
                            .when(!compact, |el| {
                                el.child(
                                    icon(symbol)
                                        .when(self.active == side, |el| el.text_color(rgb(AMBER))),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_ellipsis_start()
                                    .text_size(px(13.))
                                    .child(StyledText::new(label).with_highlights([(
                                        file_name,
                                        HighlightStyle {
                                            color: Some(rgb(INK).into()),
                                            font_weight: Some(FontWeight::SEMIBOLD),
                                            ..Default::default()
                                        },
                                    )])),
                            ),
                    )
                    .child(
                        tool(("find", side), I::Search, "Find in file")
                            .disabled(doc.buffer.is_none())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.focus_tab(side, w, cx);
                                if let Some(b) = s.panes[side]
                                    .editor
                                    .as_ref()
                                    .and_then(|d| d.buffer.as_ref())
                                {
                                    b.state.update(cx, |state, cx| state.open_search(false, cx));
                                }
                            })),
                    )
                    .child(
                        tool(("wrap", side), I::TextWrap, "Toggle word wrap")
                            .disabled(doc.buffer.is_none())
                            .when(wrap, |el| el.text_color(rgb(AMBER)))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if let Some(b) = s.panes[side]
                                    .editor
                                    .as_mut()
                                    .and_then(|d| d.buffer.as_mut())
                                {
                                    b.wrap = !b.wrap;
                                    b.state
                                        .update(cx, |state, cx| state.set_soft_wrap(b.wrap, w, cx));
                                    s.focus_tab(side, w, cx);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        tool(("reload-editor", side), I::RefreshCw, "Reload file")
                            .disabled(busy)
                            .on_click(cx.listener(move |s, _, w, cx| s.reload_editor(side, w, cx))),
                    )
                    .child(
                        Button::new(("save-editor", side))
                            .small()
                            .primary()
                            .icon(I::Save)
                            .label("Save")
                            .disabled(busy || !doc.dirty)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.save_editor(side, AfterSave::Stay, w, cx)
                            })),
                    )
                    .child(tool(("new-tab", side), I::Plus, "Open a new tab").on_click(
                        cx.listener(move |s, _, w, cx| {
                            let location = s.panes[side]
                                .editor
                                .as_ref()
                                .map(|doc| doc.location.clone());
                            s.new_tab(side, location, cx);
                            s.focus.focus(w, cx);
                        }),
                    )),
            );
        if let Some(message) = &pane.error {
            view = view.child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(rgb(0x382625))
                    .text_color(rgb(WARN))
                    .child(icon(I::TriangleAlert))
                    .child(
                        div()
                            .id(("editor-error", side))
                            .flex_1()
                            .min_w_0()
                            .max_h(px(64.))
                            .overflow_y_scroll()
                            .text_size(px(13.))
                            .child(message.clone()),
                    )
                    .child(
                        Button::new(("reload-error", side))
                            .small()
                            .label("Reload")
                            .disabled(busy)
                            .on_click(cx.listener(move |s, _, w, cx| s.reload_editor(side, w, cx))),
                    ),
            );
        }
        let Some(buffer) = &doc.buffer else {
            return view.when(loading, |el| {
                el.child(
                    h_flex()
                        .flex_1()
                        .justify_center()
                        .text_color(rgb(SUB))
                        .child("Reading file…"),
                )
            });
        };
        let state = buffer.state.read(cx);
        let cursor = state.cursor_position();
        let (status, color) = if loading {
            ("Reloading…", SUB)
        } else if doc.saving {
            ("Saving…", SUB)
        } else if doc.dirty {
            ("Modified", AMBER)
        } else {
            ("Saved", MINT)
        };
        let lang = match language(&doc.item.name) {
            "text" => "Plain text".into(),
            "javascript" => "JavaScript".into(),
            "typescript" => "TypeScript".into(),
            "python" => "Python".into(),
            "markdown" => "Markdown".into(),
            "rust" => "Rust".into(),
            "bash" => "Bash".into(),
            other => other.to_ascii_uppercase(),
        };
        view.child(
            div().flex_1().min_h_0().overflow_hidden().child(
                Editor::new(&buffer.state)
                    .aria_label(doc.path())
                    .appearance(false)
                    .bordered(false)
                    .readonly(loading || self.transfers.closing())
                    .text_size(px(14.))
                    .h(relative(1.))
                    .w_full()
                    .gutter_style(
                        GutterStyle::default()
                            .with_line_number_color(rgb(0x959daa).into())
                            .with_active_line_number_color(rgb(AMBER).into())
                            .with_line_number_font_size(px(12.))
                            .with_gap(px(16.)),
                    ),
            ),
        )
        .child(
            h_flex()
                .h(px(40.))
                .flex_shrink_0()
                .bg(rgb(FOOTER))
                .border_t_1()
                .border_color(rgb(LINE))
                .px_3()
                .gap_3()
                .text_size(px(12.))
                .text_color(rgb(SUB))
                .child(text(status).text_color(rgb(color)).flex_1())
                .child(text(format!(
                    "Ln {}, Col {}",
                    cursor.line + 1,
                    cursor.character + 1
                )))
                .when(!compact, |el| el.child("UTF-8"))
                .child(text(lang).text_color(rgb(INK))),
        )
    }
}
