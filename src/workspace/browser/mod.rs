mod input;
pub(super) mod path;
mod row;
mod sidebar;

use super::*;

const SIZE_WIDTH: f32 = 82.;
const MODIFIED_WIDTH: f32 = 132.;

struct Drag {
    side: usize,
    row: usize,
    revision: uuid::Uuid,
}

pub(super) fn file_icon(colors: Colors, item: &Entry) -> Icon {
    let (name, color) = match item.kind {
        Kind::Bucket => (I::Cylinder, colors.accent),
        Kind::Folder => (I::Folder, colors.warning),
        Kind::File => match item
            .name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "mp4" | "mov" | "mkv" | "avi" | "webm" => (I::Film, colors.muted),
            "png" | "webp" | "jpg" | "jpeg" | "gif" | "svg" => (I::Image, colors.success),
            "zip" | "tar" | "gz" | "xz" | "rar" | "7z" => (I::Archive, colors.muted),
            "json" | "xml" | "rs" | "toml" | "html" | "js" => (I::FileCode, colors.accent),
            _ => (I::FileText, colors.muted),
        },
    };
    icon(name).text_color(color)
}

fn navigation_button(
    colors: Colors,
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .cursor_pointer()
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|el| el.border_color(colors.accent))
}

impl Workspace {
    fn headings(&self, side: usize, compact: bool, cx: &Context<Self>) -> Div {
        let colors = tokens(cx).colors;
        let pane = &self.panes[side];
        let mut headings = h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .px(px(18.))
            .gap_2()
            .bg(colors.control)
            .border_b_1()
            .border_color(colors.border)
            .text_size(px(12.))
            .text_color(colors.muted)
            .font_weight(FontWeight::SEMIBOLD);
        for (i, label) in [tr(cx, "ow-name"), tr(cx, "ow-size"), tr(cx, "ow-date")]
            .into_iter()
            .enumerate()
        {
            if i == 2 && compact {
                continue;
            }
            headings = headings.child(
                navigation_button(
                    colors,
                    (if side == 0 { "sort-l" } else { "sort-r" }, i),
                    format!("{} {label}", tr(cx, "ow-sort")),
                )
                .when(i == 0, |el| el.flex_1())
                .when(i > 0, |el| {
                    el.w(px(if i == 1 { SIZE_WIDTH } else { MODIFIED_WIDTH }))
                        .justify_end()
                })
                .gap_1()
                .h_full()
                .hover(|el| el.text_color(colors.text))
                .when(i == 0, |el| el.child(label.clone()))
                .when(i == pane.sort, |el| {
                    el.text_color(colors.text).child(
                        icon(if pane.descending {
                            I::ArrowDown
                        } else {
                            I::ArrowUp
                        })
                        .size(px(13.)),
                    )
                })
                .when(i != 0, |el| el.child(label))
                .on_click(cx.listener(move |s, _, _, cx| {
                    let p = &mut s.panes[side];
                    p.descending = i == p.sort && !p.descending;
                    p.sort = i;
                    let keep = p.selection();
                    p.sort(keep);
                    if let Some(row) = p.anchor {
                        p.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                    }
                    cx.notify()
                })),
            );
        }
        headings
    }

    fn empty_pane(&self, side: usize, cx: &Context<Self>) -> Div {
        let colors = tokens(cx).colors;
        let pane = &self.panes[side];
        let loc = pane.location.as_ref();
        let mut empty = v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap_3()
            .px_5()
            .text_color(colors.muted);
        if loc.is_none() {
            empty = empty
                .child(icon(I::Cloud).size(px(32.)))
                .child(
                    div()
                        .text_center()
                        .child(tr(cx, "ow-start"))
                        .text_color(colors.text)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .when(self.sidebar && !self.settings.profiles.is_empty(), |el| {
                    el.child(text(tr(cx, "ow-saved-servers")).text_size(px(13.)))
                })
                .child(
                    Button::new(("start", side))
                        .primary()
                        .label(tr(cx, "ow-add"))
                        .icon(I::Plus)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.active = side;
                            s.connection(None, w, cx)
                        })),
                )
                .child(
                    Button::new(("pick-local", side))
                        .ghost()
                        .icon(I::FolderOpen)
                        .label(tr(cx, "ow-local-folder"))
                        .on_click(cx.listener(move |s, _, w, cx| s.choose_local(side, w, cx))),
                );
        } else if let Some(err) = &pane.error {
            empty = empty
                .child(
                    h_flex()
                        .gap_2()
                        .text_color(colors.danger)
                        .child(icon(I::TriangleAlert))
                        .child(tr(cx, "ow-load-error")),
                )
                .child(
                    div()
                        .id(("list-error", side))
                        .max_h(px(88.))
                        .overflow_y_scroll()
                        .text_color(colors.muted)
                        .text_size(px(13.))
                        .child(err.clone()),
                )
                .child(
                    Button::new(("retry-list", side))
                        .label(tr(cx, "tn-retry"))
                        .on_click(cx.listener(move |s, _, _, cx| s.reload(side, cx))),
                );
        } else {
            let (symbol, message) = if pane.loading.is_some() {
                (I::RefreshCw, tr(cx, "ow-loading"))
            } else if !pane.filter.is_empty() {
                (I::Search, tr(cx, "ow-no-matches"))
            } else if loc.is_some_and(Location::is_root) {
                (I::Cylinder, tr(cx, "ow-no-buckets"))
            } else {
                (I::FolderOpen, tr(cx, "ow-empty"))
            };
            empty = empty.child(icon(symbol).size(px(24.))).child(message);
        }
        empty
    }

    pub(super) fn pane(&self, side: usize, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let pane = &self.panes[side];
        let shell = v_flex()
            .id(("pane", side))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(side == 0, |el| el.border_r_1().border_color(colors.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| {
                    s.active = side;
                    cx.notify()
                }),
            )
            .when(
                self.panes
                    .iter()
                    .any(|tabs| tabs.pages.len() > 1 || tabs.editor.is_some()),
                |el| el.child(self.tab_bar(side, cx)),
            );
        if let Some(doc) = &pane.editor {
            return shell.child(self.editor_view(side, doc, compact, cx));
        }
        let count = pane.rows.len();
        let loc = pane.location.as_ref();
        let active = self.active == side;
        let (path, footer_info) = self.path_bar(side, cx);
        let content = if count > 0 {
            uniform_list(
                ("files", side),
                count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter(|&i| i < s.panes[side].rows.len())
                        .map(|i| s.row(side, i, compact, cx).into_any_element())
                        .collect()
                }),
            )
            .track_scroll(&pane.scroll)
            .flex_1()
            .min_h_0()
            .into_any_element()
        } else {
            self.empty_pane(side, cx).into_any_element()
        };
        shell
            .on_drop(cx.listener(move |s, d: &Drag, w, cx| {
                if side == d.side {
                    return;
                }
                if s.panes[d.side].revision != d.revision {
                    return s.warn("The source changed. Drag the files again", cx);
                }
                if !s.panes[d.side].selected.contains(&d.row) {
                    s.select(d.side, d.row, Modifiers::default(), w, cx)
                }
                s.active = d.side;
                s.copy_selection(false, w, cx)
            }))
            .on_drop(
                cx.listener(move |s, d: &ExternalPaths, _, cx| s.external(side, d.paths(), cx)),
            )
            .child(path)
            .when(!pane.filter.is_empty(), |el| {
                el.child(
                    h_flex()
                        .px_3()
                        .bg(colors.surface)
                        .gap_2()
                        .child(icon(I::Search))
                        .child(text(pane.filter.clone()).flex_1())
                        .child(
                            tool(("reset", side), I::X, tr(cx, "ow-clear-filter")).on_click(
                                cx.listener(move |s, _, _, cx| {
                                    s.panes[side].filter.clear();
                                    s.reload(side, cx)
                                }),
                            ),
                        ),
                )
            })
            .when(loc.is_some(), |el| {
                el.child(self.headings(side, compact, cx))
            })
            .child(content)
            .when(loc.is_some(), |el| {
                el.child(
                    h_flex()
                        .h(px(40.))
                        .flex_shrink_0()
                        .px(px(18.))
                        .gap_2()
                        .bg(colors.surface)
                        .border_t_1()
                        .border_color(colors.border)
                        .text_size(px(12.))
                        .text_color(colors.muted)
                        .child(text(pane.summary(catalog(cx))).flex_shrink_0().when(
                            !pane.selected.is_empty(),
                            |el| {
                                el.font_weight(FontWeight::SEMIBOLD).text_color(if active {
                                    colors.accent
                                } else {
                                    colors.text
                                })
                            },
                        ))
                        .child(text(footer_info).flex_1().text_right()),
                )
            })
    }
}
