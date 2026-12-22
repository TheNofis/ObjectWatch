use super::*;

#[derive(Default)]
pub(super) struct Pane {
    pub(super) editor: Option<Box<editor::Document>>,
    pub(super) location: Option<Location>,
    pub(super) back: Vec<Location>,
    pub(super) rows: Vec<Entry>,
    pub(super) selected: BTreeSet<usize>,
    pub(super) anchor: Option<usize>,
    pub(super) sort: usize,
    pub(super) descending: bool,
    pub(super) filter: String,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) revision: uuid::Uuid,
    pub(super) loading: Option<PendingRead>,
    pub(super) stale: bool,
    pub(super) error: Option<String>,
}

impl Pane {
    pub(super) fn summary(&self, messages: &Catalog) -> String {
        if self.error.is_some() || self.loading.is_some() {
            return String::new();
        }
        if self.selected.is_empty() {
            return counted(messages, "ow-items", self.rows.len());
        }
        let selected = counted(messages, "ow-selected", self.selected.len());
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

    pub(super) fn selection(&self) -> Vec<Entry> {
        self.selected
            .iter()
            .filter_map(|&i| self.rows.get(i).cloned())
            .collect()
    }
    pub(super) fn sort(&mut self, keep: Vec<Entry>) {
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

    pub(super) fn cursor(&self, up: bool, extend: bool) -> Option<usize> {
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

impl Workspace {
    pub(super) fn navigate(&mut self, side: usize, location: Location, cx: &mut Context<Self>) {
        self.open_at(side, location, None, cx)
    }

    pub(super) fn open_at(
        &mut self,
        side: usize,
        location: Location,
        selected: Option<Entry>,
        cx: &mut Context<Self>,
    ) {
        if self.panes[side].editor.is_some() {
            self.new_tab(side, None, cx);
        }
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

    pub(super) fn reload(&mut self, side: usize, cx: &mut Context<Self>) {
        self.load_rows(side, self.panes[side].selection(), cx)
    }

    fn load_rows(&mut self, side: usize, keep: Vec<Entry>, cx: &mut Context<Self>) {
        let pane = &mut self.panes[side];
        let Some(location) = pane.location.clone() else {
            return;
        };
        let request = uuid::Uuid::new_v4();
        pane.revision = request;
        pane.stale = false;
        pane.rows.clear();
        pane.selected.clear();
        pane.anchor = None;
        pane.error = None;
        let show_hidden = self.settings.show_hidden;
        let filter = pane.filter.to_lowercase();
        let task = self.task(
            async move {
                let mut rows = location.list().await?;
                if !show_hidden && matches!(location, Location::Local(_)) {
                    rows.retain(|e| !e.name.starts_with('.'));
                }
                let buckets = location
                    .is_root()
                    .then(|| rows.iter().map(|e| e.name.clone()).collect::<Vec<_>>());
                if !filter.is_empty() {
                    rows.retain(|e| e.name.to_lowercase().contains(&filter));
                }
                Ok((rows, buckets))
            },
            move |this, result, _| {
                let Some(pane) = this.panes[side]
                    .pages
                    .iter_mut()
                    .find(|p| p.loading.as_ref().is_some_and(|r| r.ticket == request))
                else {
                    return;
                };
                pane.loading = None;
                match result {
                    Ok((rows, buckets)) => {
                        if let (Some(Location::S3(r, ..)), Some(names)) = (&pane.location, buckets)
                        {
                            this.buckets.insert(r.profile.id.clone(), names);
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
        self.panes[side].loading = Some(PendingRead {
            ticket: request,
            task,
        });
        cx.notify();
    }

    pub(super) fn refresh_all(&mut self, cx: &mut Context<Self>) {
        self.refresh_folders(|_| true, cx);
    }

    pub(super) fn refresh_folders(
        &mut self,
        matches: impl Fn(&Location) -> bool,
        cx: &mut Context<Self>,
    ) {
        for side in 0..2 {
            for tab in &mut self.panes[side].pages {
                tab.stale |= tab.location.as_ref().is_some_and(&matches);
            }
            if self.panes[side].stale {
                self.reload(side, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BTreeSet, Entry, Kind, Pane, PendingRead};
    use super::{Catalog, english};

    #[tokio::test]
    async fn closing_a_tab_aborts_its_pending_read() {
        let worker = tokio::spawn(std::future::pending::<()>());
        let pane = Pane {
            loading: Some(PendingRead {
                ticket: uuid::Uuid::new_v4(),
                task: worker.abort_handle(),
            }),
            ..Pane::default()
        };
        drop(pane);
        assert!(worker.await.unwrap_err().is_cancelled());
    }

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
        let mut messages = english();
        // Fluent изолирует подставленные числа от направления окружающего текста.
        let summary = |pane: &Pane, messages: &Catalog| {
            pane.summary(messages).replace(['\u{2068}', '\u{2069}'], "")
        };
        assert_eq!(summary(&pane, &messages), "2 items");
        pane.selected.insert(0);
        assert_eq!(summary(&pane, &messages), "1 selected  ·  2.4 KB");
        pane.selected.insert(1);
        assert_eq!(summary(&pane, &messages), "2 selected");
        messages.select(Some("ru"));
        assert_eq!(summary(&pane, &messages), "Выбрано 2");
        pane.selected.clear();
        assert_eq!(summary(&pane, &messages), "2 элемента");
        pane.error = Some("Offline".into());
        assert!(pane.summary(&messages).is_empty());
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
