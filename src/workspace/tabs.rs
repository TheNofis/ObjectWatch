use super::*;
use std::ops::{Deref, DerefMut};
use tnengine::components::tab::{Tab, TabBar};

pub(super) struct Tabs {
    pub pages: Vec<Pane>,
    pub index: usize,
    pub connecting: u64,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            pages: vec![Pane::default()],
            index: 0,
            connecting: 0,
        }
    }
}

impl Deref for Tabs {
    type Target = Pane;
    fn deref(&self) -> &Pane {
        &self.pages[self.index]
    }
}

impl DerefMut for Tabs {
    fn deref_mut(&mut self) -> &mut Pane {
        &mut self.pages[self.index]
    }
}

impl Tabs {
    pub(super) fn editor_index(&self, location: &Location, name: &str) -> Option<usize> {
        let folder = location.bookmark();
        self.pages.iter().position(|page| {
            page.editor
                .as_ref()
                .is_some_and(|doc| doc.item.name == name && doc.location.bookmark() == folder)
        })
    }

    fn close(&mut self, index: usize) {
        if index >= self.pages.len() {
            return;
        }
        if self.pages.len() == 1 {
            if self.pages[index].editor.is_some() {
                self.pages[index] = Pane::default();
            }
            return;
        }
        self.pages.remove(index);
        if index < self.index || self.index == self.pages.len() {
            self.index -= 1;
        }
    }
}

impl Pane {
    pub(super) fn label(&self, messages: &Catalog) -> String {
        if let Some(doc) = &self.editor {
            return doc.item.name.clone();
        }
        match &self.location {
            None => messages.text("ow-tab-name"),
            Some(Location::Local(p)) if dirs::home_dir().as_ref() == Some(p) => {
                messages.text("ow-home")
            }
            Some(Location::Local(p)) => p
                .file_name()
                .unwrap_or(p.as_os_str())
                .to_string_lossy()
                .to_string(),
            Some(Location::Files(server, dir)) => {
                let name = dir
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                if name.is_empty() {
                    server.profile.name.clone()
                } else {
                    format!("{} · {name}", server.profile.name)
                }
            }
            Some(Location::S3(r, b, _)) if b.is_empty() => r.profile.name.clone(),
            Some(Location::S3(r, b, p)) => {
                let name = if p.is_empty() {
                    b
                } else {
                    p.trim_end_matches('/').rsplit('/').next().unwrap_or(b)
                };
                format!("{} · {name}", r.profile.name)
            }
        }
    }
}

impl Workspace {
    pub(super) fn new_tab(
        &mut self,
        side: usize,
        location: Option<Location>,
        cx: &mut Context<Self>,
    ) {
        let tabs = &mut self.panes[side];
        tabs.index += 1;
        tabs.pages.insert(tabs.index, Pane::default());
        tabs.connecting += 1;
        self.active = side;
        if let Some(loc) = location {
            self.navigate(side, loc, cx)
        }
        cx.notify();
    }

    pub(super) fn select_tab(
        &mut self,
        side: usize,
        index: usize,
        close: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.panes[side].pages.len() {
            return;
        }
        if close && self.confirm_editor_close(side, index, false, w, cx) {
            return;
        }
        let tabs = &mut self.panes[side];
        if close {
            tabs.close(index)
        } else {
            tabs.index = index
        }
        tabs.connecting += 1;
        self.active = side;
        self.focus_tab(side, w, cx);
        if self.panes[side].stale {
            self.reload(side, cx)
        }
        cx.notify()
    }

    pub(super) fn tab_bar(&self, side: usize, cx: &Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).colors;
        let tabs = &self.panes[side];
        let mut bar = TabBar::new(("tabs", side))
            .underline()
            .small()
            .menu(true)
            .selected_index(tabs.index)
            .max_width(px(186.))
            .on_click(cx.listener(move |s, i: &usize, w, cx| s.select_tab(side, *i, false, w, cx)));
        for (i, pane) in tabs.pages.iter().enumerate() {
            let label = pane.label(catalog(cx));
            let name = pane
                .location
                .as_ref()
                .map(Location::describe)
                .unwrap_or_else(|| label.clone());
            let mut tab = Tab::new().label(label).aria_label(name);
            if let Some(doc) = &pane.editor {
                let mut title = doc.path();
                if doc.dirty {
                    title.push_str(" · ");
                    title.push_str(&tr(cx, "ow-date"));
                    tab = tab.prefix(
                        div()
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(7.)).rounded_full().bg(colors.accent)),
                    );
                } else {
                    tab = tab.prefix(browser::file_icon(colors, &doc.item).size(px(14.)));
                }
                tab = tab.aria_label(title);
            }
            if tabs.pages.len() > 1 || pane.editor.is_some() {
                let key = if side == 0 {
                    "close-left"
                } else {
                    "close-right"
                };
                tab = tab.suffix(tool((key, i), I::X, tr(cx, "ow-close-tab")).on_click(
                    cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.select_tab(side, i, true, w, cx)
                    }),
                ));
            }
            bar = bar.child(tab);
        }
        div().flex_shrink_0().px_3().bg(colors.surface).child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::english;
    use super::{Entry, Kind, Location, Pane, Tabs, editor::Document};

    #[test]
    fn editor_tabs_follow_the_file_path_and_can_close_after_their_folder() {
        let messages = english();
        let mut tabs = Tabs::default();
        let folder = Location::Local("project".into());
        let item = Entry {
            kind: Kind::File,
            ..Entry::folder("main.rs")
        };
        tabs.pages.push(Pane {
            editor: Some(Box::new(Document::new(folder.clone(), item))),
            ..Pane::default()
        });
        tabs.index = 1;
        assert_eq!(tabs.label(&messages), "main.rs");
        assert!(tabs.location.is_none());
        assert_eq!(tabs.editor_index(&folder, "main.rs"), Some(1));
        assert_eq!(tabs.editor_index(&folder, "lib.rs"), None);
        assert_eq!(
            tabs.editor_index(&Location::Local("other".into()), "main.rs"),
            None
        );
        tabs.close(0);
        assert_eq!(tabs.label(&messages), "main.rs");
        tabs.close(0);
        assert_eq!(tabs.label(&messages), "New tab");
        assert!(tabs.editor.is_none());
    }

    #[test]
    fn destination_label_follows_the_selected_tab() {
        let messages = english();
        let mut tabs = Tabs::default();
        for folder in ["exports", "Загрузки"] {
            tabs.pages.push(Pane {
                location: Some(Location::Local(
                    std::path::Path::new("projects").join(folder),
                )),
                ..Pane::default()
            });
        }
        tabs.index = 2;
        assert_eq!(tabs.label(&messages), "Загрузки");
        tabs.close(2);
        assert_eq!(tabs.label(&messages), "exports");
    }

    #[test]
    fn closing_tabs_keeps_active_view_and_last_tab() {
        let mut tabs = Tabs::default();
        for name in ["one", "two"] {
            tabs.pages.push(Pane {
                filter: name.into(),
                ..Pane::default()
            });
        }
        tabs.index = 2;
        tabs.close(0);
        assert_eq!(tabs.filter, "two");
        tabs.close(1);
        assert_eq!(tabs.filter, "one");
        tabs.close(0);
        assert_eq!(tabs.pages.len(), 1);
    }
}
