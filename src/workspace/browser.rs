use super::*;
use gpui_component::menu::{ContextMenuExt, PopupMenuItem};

struct Drag {
    side: usize,
    row: usize,
    revision: uuid::Uuid,
}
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

pub(super) fn file_icon(item: &Entry) -> Icon {
    let (name, color) = match item.kind {
        Kind::Bucket => (I::Cylinder, AMBER),
        Kind::Folder => (I::Folder, 0xefb962),
        Kind::File => match item
            .name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "mp4" | "mov" | "mkv" | "avi" | "webm" => (I::Film, 0xa7bce1),
            "png" | "webp" | "jpg" | "jpeg" | "gif" | "svg" => (I::Image, 0x93d4bd),
            "zip" | "tar" | "gz" | "xz" | "rar" | "7z" => (I::Archive, SUB),
            "json" | "xml" | "rs" | "toml" | "html" | "js" => (I::FileCode, 0xb7b4ee),
            _ => (I::FileText, SUB),
        },
    };
    icon(name).text_color(rgb(color))
}

fn side_item(
    id: impl Into<ElementId>,
    i: I,
    name: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let name = name.into();
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .h(px(35.))
        .px_2()
        .gap_2()
        .rounded_md()
        .cursor_pointer()
        .hover(|el| el.bg(rgb(HOVER)))
        .when(selected, |el| {
            el.bg(rgb(0x393127))
                .text_color(rgb(AMBER))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .child(icon(i))
        .child(text(name).flex_1())
}
fn heading(label: &'static str) -> Div {
    h_flex()
        .mt_4()
        .mb_1()
        .px_2()
        .h(px(26.))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(MUTED))
        .child(text(label).flex_1())
}

impl Workspace {
    pub(super) fn sidebar(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let home = dirs::home_dir().unwrap_or_default();
        let mut list = v_flex()
            .id("side-list")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .child(heading("LOCATIONS"))
            .child(
                side_item("home", I::HardDrive, "This computer", false).on_click(cx.listener(
                    move |s, _, _, cx| s.navigate(s.active, Location::Local(home.clone()), cx),
                )),
            )
            .child(
                side_item("recent", I::ClockArrowLeft, "Recent", false)
                    .on_click(cx.listener(|s, _, w, cx| s.recent(w, cx))),
            )
            .child(
                side_item("pick", I::FolderOpen, "Open folder…", false)
                    .on_click(cx.listener(|s, _, w, cx| s.choose_local(s.active, w, cx))),
            )
            .child(
                heading("CONNECTIONS").child(
                    tool("connection", I::Plus, "Add connection")
                        .on_click(cx.listener(|s, _, w, cx| s.connection(None, w, cx))),
                ),
            );
        if self.settings.profiles.is_empty() {
            list = list.child(
                side_item("add-first", I::Cloud, "Add connection", false)
                    .on_click(cx.listener(|s, _, w, cx| s.connection(None, w, cx))),
            );
        }
        for (i, p) in self.settings.profiles.iter().enumerate() {
            let profile = p.clone();
            let online = self.remotes.contains_key(&p.id);
            let buckets = self.buckets.get(&p.id);
            list = list.child(
                h_flex()
                    .child(
                        side_item(("connect", i), I::Cloud, p.name.clone(), false)
                            .flex_1()
                            .min_w_0()
                            .when(online, |el| {
                                el.child(icon(I::Check).text_color(rgb(0x7ed4b5)).size(px(14.)))
                            })
                            .on_click(cx.listener(move |s, _, w, cx| {
                                let target = if s.panes[1].location.is_none() {
                                    1
                                } else {
                                    s.active
                                };
                                s.open_profile(profile.clone(), target, None, w, cx)
                            })),
                    )
                    .child(
                        tool(("edit", i), I::Ellipsis, "Edit connection")
                            .on_click(cx.listener(move |s, _, w, cx| s.connection(Some(i), w, cx))),
                    ),
            );
            if let Some(buckets) = buckets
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
                            SharedString::from(format!("bucket-{i}-{j}")),
                            I::Cylinder,
                            b.clone(),
                            active,
                        )
                        .pl(px(32.))
                        .text_size(px(13.))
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
            heading("BOOKMARKS").child(
                tool("bookmark", I::Star, "Bookmark current location")
                    .on_click(cx.listener(|s, _, _, cx| s.bookmark(cx))),
            ),
        );
        for (i, bookmark) in self.settings.bookmarks.iter().enumerate() {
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
            list = list.child(
                h_flex()
                    .child(
                        side_item(("mark", i), I::Folder, label, false)
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(move |s, _, w, cx| s.visit(mark.clone(), w, cx))),
                    )
                    .child(
                        tool(("unmark", i), I::X, "Remove bookmark").on_click(cx.listener(
                            move |s, _, _, cx| {
                                let mut next = s.settings.clone();
                                next.bookmarks.remove(i);
                                s.save(next, cx);
                            },
                        )),
                    ),
            );
        }
        v_flex()
            .w(px(if compact { 186. } else { 226. }))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(LINE))
            .p(px(10.))
            .text_color(rgb(0xd9dce2))
            .child(list)
            .child(
                side_item(
                    "jobs",
                    I::RefreshCw,
                    if self.comparing.is_some() {
                        "Cancel comparison"
                    } else {
                        "Sync jobs"
                    },
                    false,
                )
                .on_click(cx.listener(|s, _, w, cx| {
                    if s.comparing.is_some() {
                        s.sync(w, cx)
                    } else {
                        s.sync_jobs(w, cx)
                    }
                })),
            )
            .child(
                side_item("settings", I::Settings2, "Settings", false)
                    .on_click(cx.listener(|s, _, w, cx| s.preferences(w, cx))),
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

    fn go_back(&mut self, side: usize, cx: &mut Context<Self>) {
        if let Some(loc) = self.panes[side].back.pop() {
            self.panes[side].location = None;
            self.navigate(side, loc, cx)
        }
    }
    fn up(&mut self, side: usize, cx: &mut Context<Self>) {
        if let Some(parent) = self.panes[side]
            .location
            .as_ref()
            .and_then(Location::parent)
        {
            self.navigate(side, parent, cx);
        }
    }

    fn select(
        &mut self,
        side: usize,
        index: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &mut self.panes[side];
        if index >= pane.rows.len() {
            return;
        }
        self.active = side;
        self.focus.focus(window, cx);
        if modifiers.shift
            && let Some(start) = pane.anchor
        {
            pane.selected = (start.min(index)..=start.max(index)).collect();
        } else {
            if !modifiers.secondary(cx) {
                pane.selected.clear()
            }
            if !pane.selected.insert(index) {
                pane.selected.remove(&index);
            }
            pane.anchor = Some(index);
        }
        cx.notify();
    }

    fn enter(&mut self, side: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[side];
        let (Some(location), Some(entry)) = (&pane.location, pane.rows.get(row)) else {
            return;
        };
        if entry.kind == Kind::File {
            self.details(window, cx);
        } else {
            match location.child(&entry.name) {
                Ok(child) => self.navigate(side, child, cx),
                Err(e) => self.error(e, cx),
            }
        }
    }
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let side = self.active;
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        let pane = &mut self.panes[side];
        match key.key.as_str() {
            "a" if modifiers.secondary(cx) => pane.selected = (0..pane.rows.len()).collect(),
            "r" if modifiers.secondary(cx) => self.reload(side, cx),
            "f" if modifiers.secondary(cx) => self.filter(side, window, cx),
            "l" if modifiers.secondary(cx) => self.address(side, window, cx),
            "b" if modifiers.secondary(cx) => self.sidebar = !self.sidebar,
            "n" if modifiers.secondary(cx) => self.create(window, cx),
            "t" if modifiers.secondary(cx) => {
                let current = pane.location.clone();
                self.new_tab(side, current, cx)
            }
            "w" if modifiers.secondary(cx) => {
                let i = pane.index;
                self.select_tab(side, i, true, window, cx)
            }
            "tab" if modifiers.control => {
                let n = pane.pages.len();
                let i = (pane.index + if modifiers.shift { n - 1 } else { 1 }) % n;
                self.select_tab(side, i, false, window, cx);
            }
            "tab" if self.focus.is_focused(window) => self.active = 1 - side,
            "backspace" => self.up(side, cx),
            "escape" => {
                pane.selected.clear();
                pane.anchor = None;
                self.notice = None
            }
            "home" | "end" | "up" | "down" if !pane.rows.is_empty() => {
                let last = pane.rows.len() - 1;
                let idx = match key.key.as_str() {
                    "home" => 0,
                    "end" => last,
                    "up" => pane
                        .cursor(true, modifiers.shift)
                        .unwrap_or(1)
                        .saturating_sub(1),
                    _ => pane
                        .cursor(false, modifiers.shift)
                        .map_or(0, |i| i + 1)
                        .min(last),
                };
                pane.scroll.scroll_to_item(idx, ScrollStrategy::Nearest);
                self.select(side, idx, modifiers, window, cx)
            }
            "enter" if pane.selected.len() == 1 && self.focus.is_focused(window) => {
                let row = *pane.selected.first().unwrap();
                self.enter(side, row, window, cx)
            }
            "f3" => self.details(window, cx),
            "f2" => self.rename(window, cx),
            "f5" => self.copy_selection(false, window, cx),
            "f6" => self.copy_selection(true, window, cx),
            "f7" => self.create(window, cx),
            "delete" => self.delete(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn row(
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
                el.bg(rgb(if side == self.active {
                    0x483923
                } else {
                    0x303238
                }))
                .text_color(rgb(0xffdc9b))
            })
            .child(file_icon(item))
            .child(text(name.clone()).text_ellipsis_middle().flex_1().min_w_0())
            .child(
                text(if item.kind == Kind::File {
                    bytes(item.size)
                } else {
                    "—".into()
                })
                .w(px(82.))
                .text_right()
                .text_size(px(13.))
                .text_color(rgb(SUB)),
            )
            .when(!compact, |el| {
                el.child(
                    text(date)
                        .w(px(132.))
                        .text_right()
                        .text_size(px(13.))
                        .text_color(rgb(SUB)),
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
                    "Open",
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
                                "Open" => s.enter(side, index, w, cx),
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

    pub(super) fn pane(&self, side: usize, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let pane = &self.panes[side];
        let count = pane.rows.len();
        let loc = pane.location.as_ref();
        let active = self.active == side;
        let mut path = h_flex()
            .h(px(55.))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .text_color(rgb(SUB))
            .border_b_1()
            .border_color(rgb(if active { AMBER } else { LINE }))
            .child(
                tool(("back", side), I::ChevronLeft, "Back")
                    .disabled(pane.back.is_empty())
                    .on_click(cx.listener(move |s, _, _, cx| s.go_back(side, cx))),
            )
            .child(
                tool(("up", side), I::ArrowUp, "Parent folder")
                    .disabled(loc.and_then(Location::parent).is_none())
                    .on_click(cx.listener(move |s, _, _, cx| s.up(side, cx))),
            )
            .child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(LINE)));
        let mut footer_info = String::new();
        if let Some(loc) = loc {
            let (symbol, label) = match loc {
                Location::Local(dir) => {
                    footer_info = "Local".into();
                    let name = dirs::home_dir()
                        .and_then(|h| dir.strip_prefix(h).ok())
                        .map(|p| {
                            if p.as_os_str().is_empty() {
                                "Home".into()
                            } else {
                                format!("Home / {}", p.display())
                            }
                        })
                        .unwrap_or_else(|| dir.display().to_string());
                    (I::HardDrive, name)
                }
                Location::Files(server, dir) => {
                    let settings = server.settings();
                    footer_info = format!(
                        "{}  ·  {}:{}",
                        settings.protocol.label(),
                        server.profile.endpoint,
                        settings.port
                    );
                    (I::Cloud, format!("{}  ·  {dir}", server.profile.name))
                }
                Location::S3(remote, b, p) => {
                    footer_info = format!(
                        "{}  ·  {}",
                        remote.profile.name,
                        remote
                            .client
                            .config()
                            .region()
                            .map(|r| r.as_ref())
                            .unwrap_or_default()
                    );
                    if b.is_empty() {
                        (I::Cloud, remote.profile.name.clone())
                    } else {
                        (
                            I::Cylinder,
                            format!("{b}/{p}").trim_end_matches('/').replace('/', " / "),
                        )
                    }
                }
            };
            path = path
                .child(
                    h_flex()
                        .id(("address", side))
                        .role(Role::Button)
                        .aria_label(format!("Open location: {label}"))
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .px_1()
                        .h(px(32.))
                        .cursor_pointer()
                        .rounded_sm()
                        .hover(|el| el.bg(rgb(HOVER)))
                        .child(icon(symbol))
                        .child(text(label).text_color(rgb(INK)).text_ellipsis_start())
                        .on_click(cx.listener(move |s, _, w, cx| s.address(side, w, cx))),
                )
                .when(
                    matches!(loc, Location::S3(_, b, _) if !b.is_empty()),
                    |el| {
                        el.child(tool(("bucket", side), I::Info, "Bucket settings").on_click(
                            cx.listener(move |s, _, w, cx| s.bucket_settings(side, w, cx)),
                        ))
                    },
                )
                .child(
                    tool(("filter", side), I::Search, "Search or filter")
                        .on_click(cx.listener(move |s, _, w, cx| s.filter(side, w, cx))),
                )
                .child(
                    tool(("refresh", side), I::RefreshCw, "Refresh")
                        .on_click(cx.listener(move |s, _, _, cx| s.reload(side, cx))),
                );
        } else {
            path = path.child(text("Choose a location").flex_1());
        }
        path = path.child(tool(("new-tab", side), I::Plus, "Open a new tab").on_click(
            cx.listener(move |s, _, w, cx| {
                s.new_tab(side, s.panes[side].location.clone(), cx);
                s.focus.focus(w, cx)
            }),
        ));
        let mut headings = h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .px(px(18.))
            .gap_2()
            .bg(rgb(0x202327))
            .border_b_1()
            .border_color(rgb(LINE))
            .text_size(px(12.))
            .text_color(rgb(SUB))
            .font_weight(FontWeight::SEMIBOLD);
        for (i, label) in ["Name", "Size", "Modified"].into_iter().enumerate() {
            if i == 2 && compact {
                continue;
            }
            headings = headings.child(
                h_flex()
                    .id((if side == 0 { "sort-l" } else { "sort-r" }, i))
                    .role(Role::Button)
                    .aria_label(format!("Sort by {label}"))
                    .when(i == 0, |el| el.flex_1())
                    .when(i > 0, |el| {
                        el.w(px(if i == 1 { 82. } else { 132. })).justify_end()
                    })
                    .gap_1()
                    .h_full()
                    .cursor_pointer()
                    .hover(|el| el.text_color(rgb(INK)))
                    .child(label)
                    .when(i == pane.sort, |el| {
                        el.child(
                            icon(if pane.descending {
                                I::ArrowDown
                            } else {
                                I::ArrowUp
                            })
                            .size(px(13.)),
                        )
                    })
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
            let mut empty = v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap_3()
                .px_5()
                .text_color(rgb(SUB));
            if loc.is_none() {
                empty = empty
                    .child(icon(I::Cloud).size(px(28.)))
                    .child(
                        text("Connect to a server")
                            .text_color(rgb(INK))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Button::new(("start", side))
                            .primary()
                            .label("Add connection")
                            .icon(I::Plus)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.active = side;
                                s.connection(None, w, cx)
                            })),
                    )
                    .child(
                        Button::new(("pick-local", side))
                            .ghost()
                            .label("Open local folder")
                            .on_click(cx.listener(move |s, _, w, cx| s.choose_local(side, w, cx))),
                    );
            } else if let Some(err) = &pane.error {
                empty = empty
                    .child(
                        div()
                            .id(("list-error", side))
                            .max_h(px(88.))
                            .overflow_y_scroll()
                            .text_color(rgb(WARN))
                            .text_size(px(13.))
                            .child(err.clone()),
                    )
                    .child(
                        Button::new(("retry-list", side))
                            .label("Try again")
                            .on_click(cx.listener(move |s, _, _, cx| s.reload(side, cx))),
                    );
            } else {
                empty = empty.child(if pane.loading.is_some() {
                    "Loading…"
                } else if !pane.filter.is_empty() {
                    "No matching items"
                } else if loc.is_some_and(Location::is_root) {
                    "No buckets"
                } else {
                    "This folder is empty"
                });
            }
            empty.into_any_element()
        };
        let selected = pane.selected.len();
        let summary = if selected == 0 {
            quantity(count as u64, "item")
        } else {
            format!(
                "{selected} selected  ·  {}",
                bytes(
                    pane.selected
                        .iter()
                        .map(|&i| &pane.rows[i])
                        .filter(|e| e.kind == Kind::File)
                        .map(|e| e.size)
                        .sum()
                )
            )
        };
        v_flex()
            .id(("pane", side))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when(side == 0, |el| el.border_r_1().border_color(rgb(LINE)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| {
                    s.active = side;
                    cx.notify()
                }),
            )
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
            .when(self.panes.iter().any(|tabs| tabs.pages.len() > 1), |el| {
                el.child(self.tab_bar(side, cx))
            })
            .child(path)
            .when(!pane.filter.is_empty(), |el| {
                el.child(
                    h_flex()
                        .px_3()
                        .bg(rgb(BAR))
                        .gap_2()
                        .child(icon(I::Search))
                        .child(text(pane.filter.clone()).flex_1())
                        .child(
                            tool(("reset", side), I::X, "Clear filter").on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.panes[side].filter.clear();
                                    s.reload(side, cx)
                                },
                            )),
                        ),
                )
            })
            .child(headings)
            .child(content)
            .child(
                h_flex()
                    .h(px(40.))
                    .flex_shrink_0()
                    .px(px(18.))
                    .gap_2()
                    .bg(rgb(0x1b1e22))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .text_size(px(12.))
                    .text_color(rgb(SUB))
                    .child(text(summary).flex_shrink_0())
                    .child(text(footer_info).flex_1().text_right()),
            )
    }
}
