use super::*;
use tnengine::components::scroll::ScrollableElement;

fn side_item(
    colors: Colors,
    id: impl Into<ElementId>,
    i: I,
    name: impl Into<SharedString>,
    selected: bool,
) -> Button {
    let name = name.into();
    let bucket = matches!(i, I::Cylinder);
    Button::new(id)
        .ghost()
        .accessibility_label(name.clone())
        .tooltip(name.clone())
        .h(px(35.))
        .flex_shrink_0()
        .px_2()
        .text_color(colors.text)
        .when(bucket, |el| el.pl(px(32.)).h(px(32.)))
        .when(selected, |el| {
            el.bg(colors.selected)
                .text_color(colors.accent)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .child(icon(i).text_color(if selected {
            colors.accent
        } else {
            colors.muted
        }))
        .child(
            text(name)
                .flex_1()
                .min_w_0()
                .text_ellipsis_middle()
                .when(bucket, |el| el.text_size(px(13.))),
        )
}

fn heading(colors: Colors, label: SharedString) -> Div {
    h_flex()
        .mt_4()
        .mb_1()
        .px_2()
        .h(px(26.))
        .flex_shrink_0()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.muted)
        .child(text(label).flex_1())
}

impl Workspace {
    pub(in crate::workspace) fn sidebar(
        &self,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let home = dirs::home_dir().unwrap_or_default();
        let current = self.panes[self.active]
            .location
            .as_ref()
            .map(Location::bookmark);
        let at_home = matches!(&current, Some(Bookmark::Local(p)) if p == &home);
        let mut list = v_flex()
            .px(px(10.))
            .pb_1()
            .overflow_y_scrollbar()
            .id("side-list")
            .flex_1()
            .min_h_0()
            .child(heading(colors, tr(cx, "ow-locations")))
            .child(
                side_item(colors, "home", I::HardDrive, tr(cx, "ow-computer"), at_home).on_click(
                    cx.listener(move |s, _, _, cx| {
                        s.navigate(s.active, Location::Local(home.clone()), cx)
                    }),
                ),
            )
            .child(
                side_item(
                    colors,
                    "recent",
                    I::ClockArrowLeft,
                    tr(cx, "ow-recent"),
                    false,
                )
                .on_click(cx.listener(|s, _, w, cx| s.recent(w, cx))),
            )
            .child(
                side_item(colors, "pick", I::FolderOpen, tr(cx, "ow-pick"), false)
                    .on_click(cx.listener(|s, _, w, cx| s.choose_local(s.active, w, cx))),
            )
            .child(
                heading(colors, tr(cx, "ow-connections")).child(
                    tool("connection", I::Plus, tr(cx, "ow-add"))
                        .on_click(cx.listener(|s, _, w, cx| s.connection(None, w, cx))),
                ),
            );
        if self.settings.profiles.is_empty() {
            list = list.child(
                side_item(colors, "add-first", I::Cloud, tr(cx, "ow-add"), false)
                    .on_click(cx.listener(|s, _, w, cx| s.connection(None, w, cx))),
            );
        }
        for (i, p) in self.settings.profiles.iter().enumerate() {
            list = list.child(self.connection_row(i, p, cx));
            if let Some(buckets) = self.buckets.get(&p.id)
                && let Some(Connection::S3(remote)) = self.remotes.get(&p.id)
            {
                for (j, b) in buckets.iter().take(10).enumerate() {
                    let remote = remote.clone();
                    let b = b.clone();
                    let active = self.panes.iter().any(|pane| {
                        matches!(&pane.location, Some(Location::S3(r, bucket, _))
                            if r.profile.id==p.id && bucket==&b)
                    });
                    list = list.child(
                        side_item(
                            colors,
                            SharedString::from(format!("bucket-{i}-{j}")),
                            I::Cylinder,
                            b.clone(),
                            active,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.navigate(
                                s.active,
                                Location::S3(remote.clone(), b.clone(), String::new()),
                                cx,
                            )
                        })),
                    );
                }
            }
        }
        list = list.child(
            heading(colors, tr(cx, "ow-bookmarks")).child(
                tool("bookmark", I::Star, tr(cx, "ow-bookmark"))
                    .on_click(cx.listener(|s, _, _, cx| s.bookmark(cx))),
            ),
        );
        for (i, bookmark) in self.settings.bookmarks.iter().enumerate() {
            list =
                list.child(self.bookmark_row(i, bookmark, current.as_ref() == Some(bookmark), cx));
        }
        v_flex()
            .w(px(if compact { 186. } else { 226. }))
            .flex_shrink_0()
            .bg(colors.sidebar)
            .border_r_1()
            .border_color(colors.border)
            .pb_2()
            .child(list)
            .child(
                div()
                    .h(px(1.))
                    .flex_shrink_0()
                    .mx(px(10.))
                    .my_2()
                    .bg(colors.border),
            )
            .child(
                side_item(
                    colors,
                    "jobs",
                    I::RefreshCw,
                    if self.comparing.is_some() {
                        tr(cx, "ow-cancel-compare")
                    } else {
                        tr(cx, "ow-jobs")
                    },
                    false,
                )
                .mx(px(10.))
                .on_click(cx.listener(|s, _, w, cx| {
                    if s.comparing.is_some() {
                        s.sync(w, cx)
                    } else {
                        s.sync_jobs(w, cx)
                    }
                })),
            )
            .child(
                side_item(
                    colors,
                    "appearance",
                    I::Palette,
                    tr(cx, "ow-interface"),
                    false,
                )
                .mx(px(10.))
                .on_click(|_, w, cx| Workspace::appearance(w, cx)),
            )
            .child(
                side_item(
                    colors,
                    "settings",
                    I::Settings2,
                    tr(cx, "tn-settings"),
                    false,
                )
                .mx(px(10.))
                .on_click(cx.listener(|s, _, w, cx| s.preferences(w, cx))),
            )
    }

    fn connection_row(&self, i: usize, profile: &Profile, cx: &Context<Self>) -> Div {
        let colors = tokens(cx).colors;
        let open = profile.clone();
        let edit = profile.clone();
        let online = self.remotes.contains_key(&profile.id);
        h_flex()
            .flex_shrink_0()
            .child(
                side_item(
                    colors,
                    ("connect", i),
                    I::Cloud,
                    profile.name.clone(),
                    false,
                )
                .flex_1()
                .min_w_0()
                .when(online, |el| {
                    el.child(icon(I::Check).text_color(colors.success).size(px(14.)))
                })
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.open_profile(open.clone(), s.connection_side(), None, w, cx)
                })),
            )
            .child(
                tool(("edit", i), I::Ellipsis, tr(cx, "ow-edit-server")).on_click(
                    cx.listener(move |s, _, w, cx| s.connection(Some(edit.clone()), w, cx)),
                ),
            )
    }

    fn bookmark_row(
        &self,
        i: usize,
        bookmark: &Bookmark,
        selected: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = tokens(cx).colors;
        let remove = bookmark.clone();
        let mark = bookmark.clone();
        let label = match bookmark {
            Bookmark::Local(p) => p
                .file_name()
                .unwrap_or(p.as_os_str())
                .to_string_lossy()
                .to_string(),
            Bookmark::Remote { bucket, .. } if bucket.is_empty() => {
                self.settings.describe(bookmark)
            }
            Bookmark::Remote { bucket, prefix, .. } => {
                if prefix.is_empty() {
                    bucket.clone()
                } else {
                    prefix
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or_default()
                        .into()
                }
            }
        };
        h_flex()
            .flex_shrink_0()
            .child(
                side_item(colors, ("mark", i), I::Folder, label, selected)
                    .flex_1()
                    .min_w_0()
                    .on_click(cx.listener(move |s, _, w, cx| s.visit(mark.clone(), w, cx))),
            )
            .child(
                tool(("unmark", i), I::X, tr(cx, "ow-unmark")).on_click(cx.listener(
                    move |s, _, _, cx| {
                        let mut next = s.settings.clone();
                        next.bookmarks.retain(|b| b != &remove);
                        s.save(next, cx);
                    },
                )),
            )
    }

    fn bookmark(&mut self, cx: &mut Context<Self>) {
        if let Some(loc) = &self.panes[self.active].location
            && !loc.is_root()
        {
            let mut next = self.settings.clone();
            let mark = loc.bookmark();
            if !next.bookmarks.contains(&mark) {
                next.bookmarks.push(mark);
                self.save(next, cx);
            }
        }
    }

    fn visit(&mut self, mark: Bookmark, w: &mut Window, cx: &mut Context<Self>) {
        match mark {
            Bookmark::Local(p) => self.navigate(self.active, Location::Local(p), cx),
            Bookmark::Remote {
                profile,
                bucket,
                prefix,
            } => {
                if let Some(p) = self.settings.profiles.iter().find(|p| p.id == profile) {
                    self.open_profile(p.clone(), self.active, Some((bucket, prefix)), w, cx);
                }
            }
        }
    }
}
