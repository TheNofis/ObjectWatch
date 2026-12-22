use super::*;
use objectwatch::transfer::QueueSummary;
use tnengine::components::tab::{Tab, TabBar};

fn footer(colors: Colors, totals: QueueSummary, attention: usize) -> Div {
    let QueueSummary {
        running,
        queued,
        paused: paused_count,
        upload_rate: up,
        download_rate: down,
        ..
    } = totals;
    h_flex()
        .h(px(36.))
        .flex_shrink_0()
        .px_4()
        .gap_4()
        .bg(colors.surface)
        .border_t_1()
        .border_color(colors.border)
        .text_size(px(12.))
        .text_color(colors.muted)
        .child(
            text(format!("{running} active"))
                .text_color(colors.text)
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
                .text_color(colors.danger),
            )
        })
        .child(div().flex_1())
        .child(text(format!("Upload  {}/s", bytes(up))))
        .child(text(format!("Download  {}/s", bytes(down))))
}

fn headings(colors: Colors, width: Pixels, compact: bool) -> Div {
    h_flex()
        .h(px(32.))
        .flex_shrink_0()
        .px_4()
        .gap_3()
        .bg(colors.control)
        .border_y_1()
        .border_color(colors.border)
        .text_size(px(12.))
        .text_color(colors.muted)
        .font_weight(FontWeight::SEMIBOLD)
        .child(text("File name").flex_1())
        .child(text("Route").w(width))
        .child(text("Status").w(px(STATUS_WIDTH)))
        .child(text("Progress").w(width))
        .when(!compact, |el| {
            el.child(text("Speed").w(px(100.)).text_right())
                .child(text("ETA").w(px(72.)).text_right())
        })
        .child(div().w(px(60.)))
}

impl Workspace {
    fn queue_tabs(&self, conflicts: usize, cx: &Context<Self>) -> Div {
        let count = self.transfers.ids(false).len();
        let paused = self.transfers.all_paused();
        h_flex()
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
                            s.transfers.skip(None);
                            s.pump(cx);
                        })),
                )
            })
            .when(self.history && self.transfers.ids(true).len() > 0, |el| {
                el.child(
                    Button::new("clear-history")
                        .small()
                        .ghost()
                        .label("Clear history")
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.transfers.clear_history();
                            cx.notify();
                        })),
                )
            })
            .when(self.transfers.active() > 0, |el| {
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
            )
    }

    pub(in crate::workspace) fn queue(
        &self,
        compact: bool,
        short: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let totals = self.transfers.summary();
        let queue = v_flex()
            .flex_shrink_0()
            .bg(colors.background)
            .border_t_1()
            .border_color(colors.border)
            .child(self.queue_tabs(totals.conflicts, cx));
        if self.collapsed {
            return queue.h(px(50.));
        }
        let indices = self.transfers.ids(self.history).collect::<Vec<_>>();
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
                    .border_color(colors.border)
                    .text_color(colors.muted)
                    .text_size(px(13.))
                    .child(message),
            );
        }
        let width = px(if compact { 120. } else { 155. });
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
            .child(headings(colors, width, compact))
            .child(content)
            .child(footer(colors, totals, self.transfers.attention()))
    }
}
