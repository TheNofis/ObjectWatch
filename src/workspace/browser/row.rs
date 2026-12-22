use super::*;
use tnengine::components::menu::{ContextMenuExt, PopupMenuItem};

struct Preview(String);
impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(self.0.clone())
            .px_3()
            .py_2()
            .bg(rgb(BAR))
            .text_color(rgb(AMBER))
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
        let pane = &self.panes[side];
        let revision = pane.revision;
        let item = &pane.rows[index];
        let selected = pane.selected.contains(&index);
        let source = selected && side == self.active;
        let detail = if source { SELECTED_NAME } else { SUB };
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
            .h(px(36.))
            .px(px(18.))
            .gap_2()
            .cursor_pointer()
            .role(Role::ListBoxOption)
            .aria_label(name.clone())
            .aria_selected(selected)
            .when(!selected, |el| el.hover(|el| el.bg(rgb(HOVER))))
            .when(selected, |el| {
                el.bg(rgb(if source { 0x483923 } else { 0x303238 }))
                    .text_color(rgb(SELECTED_NAME))
            })
            .child(file_icon(item))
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
                .text_color(rgb(detail)),
            )
            .when(!compact, |el| {
                el.child(
                    text(date)
                        .w(px(MODIFIED_WIDTH))
                        .text_right()
                        .text_size(px(13.))
                        .text_color(rgb(detail)),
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
            .context_menu(move |mut menu, _, _| {
                for action in [
                    if kind == Kind::File { "Edit" } else { "Open" },
                    "Open in new tab",
                    "Copy to other pane",
                    "Move to other pane",
                    "Rename",
                    "Share link",
                    "Properties",
                    "Delete",
                ] {
                    if (action == "Share link" && (!remote || kind != Kind::File))
                        || (action == "Open in new tab" && kind == Kind::File)
                        || (action == "Rename" && kind == Kind::Bucket)
                        || (kind == Kind::Bucket && action.ends_with("other pane"))
                    {
                        continue;
                    }
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(action).on_click(move |_, w, cx| {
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
