use super::*;
use tnengine::components::menu::{ContextMenuExt, PopupMenuItem};

struct Preview(String);
impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).colors;
        text(self.0.clone())
            .px_3()
            .py_2()
            .bg(colors.surface)
            .text_color(colors.accent)
            .rounded_md()
            .max_w(px(280.))
    }
}

impl Workspace {
    pub(super) fn row(
        &self,
        side: usize,
        index: usize,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let pane = &self.panes[side];
        let revision = pane.revision;
        let item = &pane.rows[index];
        let selected = pane.selected.contains(&index);
        let source = selected && side == self.active;
        let detail = if source { colors.text } else { colors.muted };
        let date = item
            .modified
            .map(|ts| {
                ts.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%b %d, %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "—".into());
        let name = item.name.clone();
        let view = cx.weak_entity();
        let kind = item.kind;
        let remote = matches!(pane.location, Some(Location::S3(..)));
        h_flex()
            .id((if side == 0 { "left" } else { "right" }, index))
            .w_full()
            .h(tokens(cx).control + px(3.))
            .px(px(18.))
            .gap_2()
            .cursor_pointer()
            .role(Role::ListBoxOption)
            .aria_label(name.clone())
            .aria_selected(selected)
            .when(!selected, |el| el.hover(|el| el.bg(colors.hover)))
            .when(selected, |el| {
                el.bg(if source {
                    colors.selected
                } else {
                    colors.control
                })
                .text_color(colors.text)
            })
            .child(file_icon(colors, item))
            .child(
                text(name.clone())
                    .text_ellipsis_middle()
                    .flex_1()
                    .min_w_0()
                    .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD)),
            )
            .child(
                text(if item.kind == Kind::File {
                    bytes(item.size)
                } else {
                    "—".into()
                })
                .w(px(SIZE_WIDTH))
                .text_right()
                .text_size(px(13.))
                .text_color(detail),
            )
            .when(!compact, |el| {
                el.child(
                    text(date)
                        .w(px(MODIFIED_WIDTH))
                        .text_right()
                        .text_size(px(13.))
                        .text_color(detail),
                )
            })
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                s.select(side, index, e.modifiers(), w, cx);
                if e.click_count() == 2 {
                    s.enter(side, index, w, cx)
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, _, w, cx| {
                    if !s.panes[side].selected.contains(&index) {
                        s.select(side, index, Modifiers::default(), w, cx)
                    }
                    s.active = side;
                    cx.notify();
                }),
            )
            .on_drag(
                Drag {
                    side,
                    row: index,
                    revision,
                },
                move |_, _, _, cx| cx.new(|_| Preview(name.clone())),
            )
            .context_menu(move |mut menu, _, cx| {
                for (action, label) in [
                    if kind == Kind::File {
                        ("Edit", tr(cx, "ow-edit"))
                    } else {
                        ("Open", tr(cx, "ow-open"))
                    },
                    ("Open in new tab", tr(cx, "ow-new-tab")),
                    ("Copy to other pane", tr(cx, "ow-copy-other")),
                    ("Move to other pane", tr(cx, "ow-move-other")),
                    ("Rename", tr(cx, "ow-rename")),
                    ("Share link", tr(cx, "ow-share")),
                    ("Properties", tr(cx, "ow-properties")),
                    ("Delete", tr(cx, "ow-delete")),
                ] {
                    if (action == "Share link" && (!remote || kind != Kind::File))
                        || (action == "Open in new tab" && kind == Kind::File)
                        || (action == "Rename" && kind == Kind::Bucket)
                        || (kind == Kind::Bucket && action.ends_with("other pane"))
                    {
                        continue;
                    }
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, w, cx| {
                        let _ = view.update(cx, |s, cx| {
                            if s.panes[side].revision != revision
                                || !s.panes[side].selected.contains(&index)
                            {
                                return s.warn("The selection changed. Choose the item again", cx);
                            }
                            s.active = side;
                            match action {
                                "Open" | "Edit" => s.enter(side, index, w, cx),
                                "Open in new tab" => {
                                    let pane = &s.panes[side];
                                    if let (Some(loc), Some(item)) =
                                        (&pane.location, pane.rows.get(index))
                                    {
                                        match loc.child(&item.name) {
                                            Ok(child) => s.new_tab(side, Some(child), cx),
                                            Err(e) => s.error(e, cx),
                                        }
                                    }
                                }
                                "Copy to other pane" => s.copy_selection(false, w, cx),
                                "Move to other pane" => s.copy_selection(true, w, cx),
                                "Rename" => s.rename(w, cx),
                                "Share link" => s.share(w, cx),
                                "Delete" => s.delete(w, cx),
                                _ => s.details(w, cx),
                            }
                        });
                    }));
                }
                menu
            })
    }
}
