use super::dialogs::{check, field, input};
use super::*;
use gpui_component::dialog::DialogButtonProps;
use std::{cell::Cell, rc::Rc};

impl Workspace {
    pub(super) fn filter(&self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[side];
        let Some(loc) = pane.location.clone() else {
            return;
        };
        let can_search = matches!(loc, Location::S3(..)) && !loc.is_root();
        let state = input(&pane.filter, "Name or part of a name", false, w, cx);
        let nested = Rc::new(Cell::new(false));
        let weak = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, _, _| {
            let loc = loc.clone();
            let state = state.clone();
            let weak = weak.clone();
            let search = nested.get();
            d.confirm()
                .width(px(520.))
                .title(if search {
                    "Search objects"
                } else {
                    "Filter this folder"
                })
                .child(field(
                    if search {
                        "Relative key contains"
                    } else {
                        "Name contains"
                    },
                    &state,
                ))
                .when(can_search, |d| {
                    d.child(div().pt_3().child(check(
                        "nested-search",
                        "Include subfolders",
                        &nested,
                    )))
                })
                .when(search, |d| {
                    d.child(
                        text(loc.describe())
                            .pt_1()
                            .text_size(px(13.))
                            .text_color(rgb(SUB))
                            .text_ellipsis_middle(),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text(if search {
                    "Search"
                } else {
                    "Apply"
                }))
                .on_ok(move |_, w, cx| {
                    let query = state.read(cx).value().to_string();
                    let _ = weak.update(cx, |s, cx| {
                        if search && !query.trim().is_empty() {
                            s.find_objects(side, loc.clone(), query, None, w, cx);
                        } else {
                            s.panes[side].filter = query;
                            s.reload(side, cx);
                        }
                    });
                    true
                })
        });
    }

    fn find_objects(
        &mut self,
        side: usize,
        loc: Location,
        query: String,
        cursor: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_dialog(
            "Searching objects…",
            async move {
                let page = loc.search(&query, cursor).await?;
                Ok((loc, query, page))
            },
            move |s, (loc, query, page), w, cx| {
                let Location::S3(remote, ..) = &loc else {
                    return;
                };
                if !s
                    .remotes
                    .get(&remote.profile.id)
                    .is_some_and(|r| Arc::ptr_eq(r, remote))
                {
                    return s.warn("Connection changed. Search again", cx);
                }
                let weak = cx.weak_entity();
                let scroll = UniformListScrollHandle::new();
                let rows = Rc::new(page.rows);
                w.open_dialog(cx, move |d, w, _| {
                    let show = weak.clone();
                    let parent = loc.clone();
                    let rows = rows.clone();
                    let count = rows.len();
                    let height = px(40. * count as f32)
                        .min(w.viewport_size().height - px(280.))
                        .min(px(440.));
                    let list = uniform_list("search-results", count, move |range, _, _| {
                        range
                            .map(|i| {
                                let item = rows[i].clone();
                                let show = show.clone();
                                let parent = parent.clone();
                                h_flex()
                                    .h(px(40.))
                                    .gap_2()
                                    .w_full()
                                    .child(browser::file_icon(&item))
                                    .child(
                                        text(item.name.clone())
                                            .flex_1()
                                            .min_w_0()
                                            .text_ellipsis_middle(),
                                    )
                                    .child(text(bytes(item.size)).text_color(rgb(SUB)))
                                    .child(
                                        Button::new(("reveal", i))
                                            .small()
                                            .label("Show in folder")
                                            .on_click(move |_, w, cx| {
                                                w.close_dialog(cx);
                                                let _ = show.update(cx, |s, cx| {
                                                    match parent.locate(item.clone()) {
                                                        Ok((folder, entry)) => {
                                                            s.open_at(side, folder, Some(entry), cx)
                                                        }
                                                        Err(e) => s.error(e, cx),
                                                    }
                                                });
                                            }),
                                    )
                            })
                            .collect()
                    })
                    .track_scroll(&scroll)
                    .w_full()
                    .h(height);
                    let scope =
                        format!("{} · {} scanned on this page", loc.describe(), page.scanned);
                    d.title(text(format!("Search results for “{query}”")).text_ellipsis_middle())
                        .width(px(720.))
                        .child(text(scope).text_color(rgb(SUB)).text_ellipsis_middle())
                        .when(count == 0, |d| {
                            d.child(div().py_2().child("No matches on this page"))
                        })
                        .when(count > 0, |d| d.child(list))
                        .when_some(page.next.clone(), |d, next| {
                            let (weak, loc, query) = (weak.clone(), loc.clone(), query.clone());
                            d.child(
                                Button::new("next-search")
                                    .label("Search next page")
                                    .on_click(move |_, w, cx| {
                                        w.close_dialog(cx);
                                        let _ = weak.update(cx, |s, cx| {
                                            s.find_objects(
                                                side,
                                                loc.clone(),
                                                query.clone(),
                                                Some(next.clone()),
                                                w,
                                                cx,
                                            )
                                        });
                                    }),
                            )
                        })
                });
            },
            w,
            cx,
        )
    }
}
