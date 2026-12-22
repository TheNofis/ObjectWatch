use super::*;
use std::cell::RefCell;
use tnengine::components::checkbox::Checkbox;

impl Workspace {
    pub(super) fn review(files: Vec<Transfer>, w: &mut Window, cx: &mut Context<Self>) {
        let colors = tokens(cx).colors;
        let weak = cx.weak_entity();
        let replacements = files.iter().filter(|v| v.replace.is_some()).count();
        let files = Rc::new(files);
        let included = Rc::new(RefCell::new(
            files
                .iter()
                .map(|t| t.replace.is_none())
                .collect::<Vec<_>>(),
        ));
        let scroll = UniformListScrollHandle::new();
        w.open_dialog(cx, move |d, w, _| {
            let weak = weak.clone();
            let files = files.clone();
            let included = included.clone();
            let count = included.borrow().iter().filter(|flag| **flag).count();
            let replacing = files.iter().zip(included.borrow().iter()).filter(|(t, flag)| **flag && t.replace.is_some()).count();
            let rows = files.clone();
            let checked = included.clone();
            let height = px(40. * rows.len() as f32).min(w.viewport_size().height - px(300.)).min(px(420.));
            let list = uniform_list("review-list", rows.len(), move |range, _, _| {
                range
                    .map(|i| {
                        let t = &rows[i];
                        let flags = checked.clone();
                        let replacing = t.replace.is_some();
                        let enabled = flags.borrow()[i];
                        let path = format!("{}/{}", t.to.describe().trim_end_matches('/'), t.name);
                        h_flex()
                            .w_full()
                            .h(px(40.))
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .w(px(100.))
                                    .flex_shrink_0()
                                    .child(
                                        Checkbox::new(("include", i))
                                            .checked(enabled)
                                            .label(if replacing { "Replace" } else { "Add" })
                                            .on_click(move |value, w, _| {
                                                flags.borrow_mut()[i] = *value;
                                                w.refresh()
                                            }),
                                    ),
                            )
                            .child(text(path).flex_1().min_w_0().text_ellipsis_start().text_color(if replacing { colors.danger } else { colors.text }))
                            .child(text(bytes(t.item.size)).text_color(colors.muted))
                    })
                    .collect()
            })
            .track_scroll(&scroll)
            .w_full()
            .h(height);
            let all = included.clone();
            let add = included.clone();
            let items = files.clone();
            let buttons = h_flex()
                .gap_2()
                .pt_2()
                .child(Button::new("include-all").ghost().small().label("Select all").on_click(move |_, w, _| {
                    all.borrow_mut().fill(true);
                    w.refresh();
                }))
                .child(Button::new("additions-only").ghost().small().label("Additions only").on_click(move |_, w, _| {
                    for (flag, task) in add.borrow_mut().iter_mut().zip(items.iter()) {
                        *flag = task.replace.is_none()
                    }
                    w.refresh();
                }))
                .child(div().flex_1())
                .child(Button::new("cancel-sync").label("Cancel").on_click(|_, w, cx| w.close_dialog(cx)))
                .child(
                    Button::new("apply-sync")
                        .primary()
                        .label(if count == 1 { "Apply 1 change".to_string() } else { format!("Apply {count} changes") })
                        .disabled(count == 0)
                        .on_click(move |_, w, cx| {
                            let tasks = files.iter().zip(included.borrow().iter()).filter(|(_, flag)| **flag).map(|(t, _)| t.clone()).collect();
                            w.close_dialog(cx);
                            let _ = weak.update(cx, |s, cx| s.enqueue(tasks, cx));
                        }),
                );
            let summary = format!("Additions   {}     ·     Replacements   {replacing} of {replacements}     ·     No deletions", count - replacing);
            d.width(px(710.))
                .title("Review changes")
                .child(div().text_size(px(13.)).text_color(colors.muted).pb_2().child(summary))
                .child(list)
                .child(buttons)
        });
    }
}
