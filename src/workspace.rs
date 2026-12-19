use gpui_kit_assets::IconName as I;
mod browser;
mod buckets;
mod connections;
use connections::Connection;
mod dialogs;
mod lifecycle;
mod properties;
mod queue;
mod search;
mod sync;
mod tabs;
mod tray;
mod versions;

use super::{
    profile::{Bookmark, Keys, Profile, Settings},
    storage::{Entry, Kind, Location, Remote, error_message, validate_name},
    transfer::{Conflict, Progress, Transfer},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use gpui_component::{
    Disableable, Icon, Sizable, TitleBar, WindowExt,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

pub const BG: u32 = 0x141619;
pub const INK: u32 = 0xf1eee8;
pub const LINE: u32 = 0x33363a;
pub const AMBER: u32 = 0xffbf52;
pub const SUB: u32 = 0xb6bcc5;
const MUTED: u32 = 0xa9afb9;
const WARN: u32 = 0xff9d87;
const MINT: u32 = 0x7ed4b5;
pub const BAR: u32 = 0x1e2024;
const HOVER: u32 = 0x292c31;
const PANEL: u32 = 0x1b1d21;
const HEADER: u32 = 0x202327;
const FOOTER: u32 = 0x1b1e22;

fn icon(name: I) -> Icon {
    Icon::new(name).size(px(17.))
}
fn tool(id: impl Into<ElementId>, name: I, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(icon(name))
        .accessibility_label(label)
        .tooltip(label)
}
fn text(s: impl Into<SharedString>) -> Div {
    div().truncate().child(s.into())
}
fn quantity(n: u64, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn bytes(n: u64) -> String {
    if n < 1000 {
        return format!("{n} B");
    }
    let mut size = n as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB"] {
        if size < 1000. {
            break;
        }
        size /= 1000.;
        unit = next;
    }
    let digits = if size >= 100. {
        0
    } else if size >= 10. {
        1
    } else {
        2
    };
    let label = format!("{size:.digits$}");
    let label = if digits == 0 {
        label.as_str()
    } else {
        label.trim_end_matches('0').trim_end_matches('.')
    };
    format!("{label} {unit}")
}

#[derive(Default)]
struct Pane {
    location: Option<Location>,
    back: Vec<Location>,
    rows: Vec<Entry>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    sort: usize,
    descending: bool,
    filter: String,
    scroll: UniformListScrollHandle,
    revision: uuid::Uuid,
    loading: Option<uuid::Uuid>,
    stale: bool,
    error: Option<String>,
}

impl Pane {
    fn summary(&self) -> String {
        if self.error.is_some() || self.loading.is_some() {
            return String::new();
        }
        if self.selected.is_empty() {
            return quantity(self.rows.len() as u64, "item");
        }
        let selected = format!("{} selected", self.selected.len());
        let mut total = 0;
        for &i in &self.selected {
            let entry = &self.rows[i];
            if entry.kind != Kind::File {
                return selected;
            }
            total += entry.size;
        }
        format!("{selected}  ·  {}", bytes(total))
    }

    fn selection(&self) -> Vec<Entry> {
        self.selected
            .iter()
            .filter_map(|&i| self.rows.get(i).cloned())
            .collect()
    }
    fn sort(&mut self, keep: Vec<Entry>) {
        self.revision = uuid::Uuid::new_v4();
        self.rows.sort_by(|a, b| {
            let order = match self.sort {
                1 => a.size.cmp(&b.size),
                2 => a.modified.cmp(&b.modified),
                _ => a.name.cmp(&b.name),
            };
            a.kind.cmp(&b.kind).then(if self.descending {
                order.reverse()
            } else {
                order
            })
        });
        self.selected.clear();
        if !keep.is_empty() {
            let entries: std::collections::HashSet<_> = keep.into_iter().collect();
            for (i, row) in self.rows.iter().enumerate() {
                if entries.contains(row) {
                    self.selected.insert(i);
                }
            }
        }
        self.anchor = self.selected.first().copied();
    }

    fn cursor(&self, up: bool, extend: bool) -> Option<usize> {
        let first = self.selected.first().copied();
        let last = self.selected.last().copied();
        if extend {
            if self.anchor == first { last } else { first }
        } else if up {
            first
        } else {
            last
        }
    }
}

pub struct Workspace {
    panes: [tabs::Tabs; 2],
    active: usize,
    focus: FocusHandle,
    settings: Settings,
    settings_error: Option<String>,
    remotes: HashMap<String, Connection>,
    buckets: HashMap<String, Vec<String>>,
    recent: Vec<Location>,
    notice: Option<(String, bool)>,
    jobs: Vec<queue::Job>,
    history: bool,
    collapsed: bool,
    sidebar: bool,
    limit: u64,
    tray: Option<tray::Tray>,
    quitting: bool,
    deleting: Option<Arc<std::sync::atomic::AtomicBool>>,
    comparing: Option<tokio::task::AbortHandle>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (settings, settings_error) = match Settings::load() {
            Ok(settings) => (settings, None),
            Err(err) => (Settings::default(), Some(format!("{err:#}"))),
        };
        let limit = settings.speed_limit;
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |s, cx| s.should_close(w, cx))
                .unwrap_or(true)
        });
        let mut view = Self {
            panes: Default::default(),
            active: 0,
            focus,
            settings,
            settings_error,
            remotes: HashMap::new(),
            buckets: HashMap::new(),
            recent: vec![],
            notice: None,
            jobs: vec![],
            history: false,
            collapsed: false,
            sidebar: true,
            limit,
            tray: tray::Tray::new(window, cx)
                .map_err(|e| eprintln!("Tray unavailable: {e}"))
                .ok(),
            quitting: false,
            deleting: None,
            comparing: None,
        };
        if let Some(home) = dirs::home_dir() {
            view.navigate(0, Location::Local(home), cx);
        }
        view
    }

    fn task<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = tokio::spawn(future);
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.into()));
            let _ = this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn error(&mut self, e: impl Into<anyhow::Error>, cx: &mut Context<Self>) {
        self.warn(error_message(&e.into()), cx);
    }

    fn warn(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.notice = Some((message.into(), true));
        cx.notify();
    }

    fn save(&mut self, next: Settings, cx: &mut Context<Self>) -> bool {
        if let Some(err) = self.settings_error.clone() {
            self.warn(err, cx);
            return false;
        }
        match next.save() {
            Ok(()) => {
                self.settings = next;
                cx.notify();
                true
            }
            Err(err) => {
                self.error(err, cx);
                false
            }
        }
    }

    fn navigate(&mut self, side: usize, location: Location, cx: &mut Context<Self>) {
        self.open_at(side, location, None, cx)
    }

    fn open_at(
        &mut self,
        side: usize,
        location: Location,
        selected: Option<Entry>,
        cx: &mut Context<Self>,
    ) {
        let pane = &mut self.panes[side];
        pane.connecting += 1;
        if let Some(prev) = pane.location.take()
            && prev.bookmark() != location.bookmark()
        {
            pane.back.push(prev);
        }
        self.recent.retain(|v| v.bookmark() != location.bookmark());
        self.recent.insert(0, location.clone());
        self.recent.truncate(12);
        pane.location = Some(location);
        pane.selected.clear();
        pane.filter.clear();
        pane.scroll = UniformListScrollHandle::new();
        self.active = side;
        self.load_rows(side, selected.into_iter().collect(), cx);
    }

    fn reload(&mut self, side: usize, cx: &mut Context<Self>) {
        self.load_rows(side, self.panes[side].selection(), cx)
    }

    fn load_rows(&mut self, side: usize, keep: Vec<Entry>, cx: &mut Context<Self>) {
        let pane = &mut self.panes[side];
        let Some(location) = pane.location.clone() else {
            return;
        };
        let request = uuid::Uuid::new_v4();
        pane.revision = request;
        pane.loading = Some(request);
        pane.stale = false;
        pane.rows.clear();
        pane.selected.clear();
        pane.anchor = None;
        pane.error = None;
        let show_hidden = self.settings.show_hidden;
        let filter = pane.filter.to_lowercase();
        let root = location.is_root().then(|| location.clone());
        self.task(
            async move {
                let mut rows = location.list().await?;
                if !show_hidden && matches!(location, Location::Local(_)) {
                    rows.retain(|e| !e.name.starts_with('.'));
                }
                Ok(rows)
            },
            move |this, result, _| {
                let Some(pane) = this.panes[side]
                    .pages
                    .iter_mut()
                    .find(|p| p.loading == Some(request))
                else {
                    return;
                };
                pane.loading = None;
                match result {
                    Ok(mut rows) => {
                        if let Some(Location::S3(r, ..)) = root {
                            this.buckets.insert(
                                r.profile.id.clone(),
                                rows.iter().map(|e| e.name.clone()).collect(),
                            );
                        }
                        if !filter.is_empty() {
                            rows.retain(|e| e.name.to_lowercase().contains(&filter));
                        }
                        pane.rows = rows;
                        pane.sort(keep);
                        if let Some(row) = pane.anchor {
                            pane.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                        }
                    }
                    Err(e) => pane.error = Some(error_message(&e)),
                }
            },
            cx,
        );
        cx.notify();
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        for side in 0..2 {
            for tab in &mut self.panes[side].pages {
                tab.stale = tab.location.is_some();
            }
            self.reload(side, cx)
        }
    }

    fn toolbar(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let source = &self.panes[self.active];
        let dest = &self.panes[1 - self.active];
        let label = match (&source.location, &dest.location) {
            (Some(Location::Local(_)), Some(Location::S3(..) | Location::Files(..))) => "Upload",
            (Some(Location::S3(..) | Location::Files(..)), Some(Location::Local(_))) => "Download",
            _ => "Copy",
        };
        let destination = dest
            .location
            .as_ref()
            .filter(|l| !l.is_root())
            .map(Location::describe);
        let show_destination = !compact && destination.is_some();
        let can_copy = !source.selected.is_empty()
            && source.location.as_ref().is_some_and(|l| !l.is_root())
            && destination.is_some();
        let share = matches!(source.location, Some(Location::S3(..)))
            && source.selected.len() == 1
            && source.rows[*source.selected.first().unwrap()].kind == Kind::File;
        TitleBar::new()
            .on_close_window(cx.listener(|s, _, w, cx| {
                if s.should_close(w, cx) {
                    w.remove_window()
                }
            }))
            .h(px(54.))
            .bg(rgb(BAR))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                h_flex()
                    .flex_1()
                    .pr_2()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .w(px(if compact { 166. } else { 206. }))
                            .gap(px(if compact { 4. } else { 8. }))
                            .pl_1()
                            .child(icon(I::Package).size(px(20.)).text_color(rgb(AMBER)))
                            .child(
                                text("ObjectWatch")
                                    .flex_1()
                                    .text_size(px(if compact { 15. } else { 17. }))
                                    .font_weight(FontWeight::BOLD),
                            )
                            .child(
                                tool("sidebar", I::PanelLeft, "Toggle sidebar")
                                    .text_color(rgb(SUB))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.sidebar = !s.sidebar;
                                        cx.notify()
                                    })),
                            ),
                    )
                    .child(
                        Button::new("copy")
                            .primary()
                            .font_weight(FontWeight::SEMIBOLD)
                            .icon(if self.active == 0 {
                                I::ArrowRight
                            } else {
                                I::ArrowLeft
                            })
                            .label(label)
                            .disabled(!can_copy)
                            .when_some(destination.as_ref(), |button, path| {
                                button.accessibility_label(format!("{label} to {path}"))
                            })
                            .tooltip(
                                destination.unwrap_or_else(|| "Open a destination first".into()),
                            )
                            .on_click(cx.listener(|s, _, w, cx| s.copy_selection(false, w, cx))),
                    )
                    .when(show_destination, |el| {
                        el.child(text("to").text_color(rgb(SUB)))
                            .child(text(dest.label()).max_w(px(220.)).text_ellipsis_middle())
                    })
                    .child(div().w(px(1.)).h(px(20.)).mx_1().bg(rgb(LINE)))
                    .child(
                        Button::new("new")
                            .ghost()
                            .icon(I::FolderPlus)
                            .label(if source.location.as_ref().is_some_and(Location::is_root) {
                                "New bucket"
                            } else {
                                "New folder"
                            })
                            .disabled(source.location.is_none())
                            .on_click(cx.listener(|s, _, w, cx| s.create(w, cx))),
                    )
                    .child(
                        Button::new("share")
                            .ghost()
                            .icon(I::Link)
                            .label("Share link")
                            .disabled(!share)
                            .on_click(cx.listener(|s, _, w, cx| s.share(w, cx))),
                    )
                    .child(
                        Button::new("sync")
                            .ghost()
                            .icon(if self.comparing.is_some() {
                                I::X
                            } else {
                                I::RefreshCw
                            })
                            .label(if self.comparing.is_some() {
                                "Cancel comparison"
                            } else {
                                "Sync folders"
                            })
                            .on_click(cx.listener(|s, _, w, cx| s.sync(w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        tool("actions", I::Ellipsis, "More actions")
                            .on_click(cx.listener(|s, _, w, cx| s.actions(w, cx))),
                    ),
            )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(1150.);
        let short = window.viewport_size().height < px(730.);
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .when(self.focus.is_focused(window), |el| {
                el.key_context("FilePanes")
            })
            .bg(rgb(BG))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .on_key_down(cx.listener(Self::key))
            .child(self.toolbar(compact, cx))
            .when_some(self.deleting.clone(), |el, stop| {
                let stopping = stop.load(Relaxed);
                el.child(
                    h_flex()
                        .px_4()
                        .py_1()
                        .gap_3()
                        .bg(rgb(BAR))
                        .child(text(if stopping {
                            "Stopping after the current item…"
                        } else {
                            "Deleting selection…"
                        }))
                        .child(
                            Button::new("stop-delete")
                                .small()
                                .label("Stop")
                                .disabled(stopping)
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    stop.store(true, Relaxed);
                                    cx.notify()
                                })),
                        ),
                )
            })
            .when_some(
                self.settings_error
                    .clone()
                    .map(|e| (e, true))
                    .or(self.notice.clone()),
                |el, (msg, error)| {
                    el.child(
                        h_flex()
                            .px_4()
                            .gap_3()
                            .py_1()
                            .bg(rgb(if error { 0x382625 } else { 0x26332c }))
                            .text_color(rgb(if error { WARN } else { 0x9fe0c0 }))
                            .child(icon(if error { I::TriangleAlert } else { I::Check }))
                            .child(
                                div()
                                    .id("notice-copy")
                                    .flex_1()
                                    .min_w_0()
                                    .max_h(px(66.))
                                    .overflow_y_scroll()
                                    .text_size(px(13.))
                                    .child(msg),
                            )
                            .child(tool("dismiss", I::X, "Dismiss").on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.notice = None;
                                    cx.notify()
                                },
                            ))),
                    )
                },
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(self.sidebar, |el| el.child(self.sidebar(compact, cx)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_h_0()
                                    .items_stretch()
                                    .child(self.pane(0, compact, cx))
                                    .child(self.pane(1, compact, cx)),
                            )
                            .child(self.queue(compact, short, cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, Entry, Kind, Pane};

    #[test]
    fn summary_only_shows_a_size_when_the_entire_selection_is_measured() {
        let mut pane = Pane {
            rows: vec![
                Entry {
                    kind: Kind::File,
                    size: 2400,
                    ..Entry::folder("credits.txt")
                },
                Entry::folder("Videos"),
            ],
            ..Pane::default()
        };
        assert_eq!(pane.summary(), "2 items");
        pane.selected.insert(0);
        assert_eq!(pane.summary(), "1 selected  ·  2.4 KB");
        pane.selected.insert(1);
        assert_eq!(pane.summary(), "2 selected");
        pane.error = Some("Offline".into());
        assert!(pane.summary().is_empty());
    }

    #[test]
    fn sorting_and_refreshing_keep_only_unchanged_entries() {
        let mut pane = Pane {
            rows: vec![Entry::folder("c"), Entry::folder("a"), Entry::folder("b")],
            selected: BTreeSet::from([0, 2]),
            ..Pane::default()
        };
        let revision = pane.revision;
        pane.sort(pane.selection());
        assert_ne!(revision, pane.revision);
        assert_eq!(pane.selected, BTreeSet::from([1, 2]));
        assert_eq!(pane.cursor(true, true), Some(2));
        pane.anchor = Some(2);
        assert_eq!(pane.cursor(false, true), Some(1));
        let keep = pane.selection();
        pane.rows[1].etag = Some("changed".into());
        pane.sort(keep);
        assert_eq!(pane.selected, BTreeSet::from([2]));
    }
}
