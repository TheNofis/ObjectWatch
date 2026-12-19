use super::*;
use gpui_component::tab::{Tab, TabBar};
use std::ops::{Deref, DerefMut};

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
    fn close(&mut self, index: usize) {
        if self.pages.len() == 1 || index >= self.pages.len() {
            return;
        }
        self.pages.remove(index);
        if index < self.index || self.index == self.pages.len() {
            self.index -= 1;
        }
    }
}

impl Pane {
    pub(super) fn label(&self) -> String {
        match &self.location {
            None => "New tab".into(),
            Some(Location::Local(p)) if dirs::home_dir().as_ref() == Some(p) => "Home".into(),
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
        let tabs = &mut self.panes[side];
        if index >= tabs.pages.len() {
            return;
        }
        if close {
            tabs.close(index)
        } else {
            tabs.index = index
        }
        tabs.connecting += 1;
        self.active = side;
        self.focus.focus(w, cx);
        if tabs.stale {
            self.reload(side, cx)
        }
        cx.notify()
    }

    pub(super) fn tab_bar(&self, side: usize, cx: &Context<Self>) -> impl IntoElement {
        let tabs = &self.panes[side];
        let mut bar = TabBar::new(("tabs", side))
            .underline()
            .small()
            .menu(true)
            .selected_index(tabs.index)
            .max_width(px(186.))
            .on_click(cx.listener(move |s, i: &usize, w, cx| s.select_tab(side, *i, false, w, cx)));
        for (i, pane) in tabs.pages.iter().enumerate() {
            let label = pane.label();
            let name = pane
                .location
                .as_ref()
                .map(Location::describe)
                .unwrap_or_else(|| label.clone());
            let mut tab = Tab::new().label(label).aria_label(name);
            if tabs.pages.len() > 1 {
                let key = if side == 0 {
                    "close-left"
                } else {
                    "close-right"
                };
                tab = tab.suffix(tool((key, i), I::X, "Close tab").on_click(cx.listener(
                    move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.select_tab(side, i, true, w, cx)
                    },
                )));
            }
            bar = bar.child(tab);
        }
        div().flex_shrink_0().px_3().bg(rgb(BAR)).child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::{Location, Pane, Tabs};
    #[test]
    fn destination_label_follows_the_selected_tab() {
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
        assert_eq!(tabs.label(), "Загрузки");
        tabs.close(2);
        assert_eq!(tabs.label(), "exports");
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
