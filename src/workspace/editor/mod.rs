mod close;
mod view;

use super::*;
use objectwatch::storage::{EDIT_LIMIT, TextFile};
use tnengine::components::{
    highlighter::Language,
    input::{EditorState, InputEvent, Rope, TextDecoration},
};

pub(super) struct Document {
    pub location: Location,
    pub item: Entry,
    pub dirty: bool,
    saving: bool,
    buffer: Option<Buffer>,
}

struct Buffer {
    state: Entity<EditorState>,
    saved: Arc<TextFile>,
    wrap: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum AfterSave {
    Stay,
    Close,
    Quit,
}

impl Document {
    pub(super) fn new(location: Location, item: Entry) -> Self {
        Self {
            location,
            item,
            dirty: false,
            saving: false,
            buffer: None,
        }
    }

    pub(super) fn path(&self) -> String {
        match &self.location {
            Location::Local(dir) => dir.join(&self.item.name).display().to_string(),
            _ => format!("{}{}", self.location.describe(), self.item.name),
        }
    }
}

fn language(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "mjs" | "cjs" => "javascript",
        "htm" => "html",
        _ => Language::from_str(&ext).name(),
    }
}

impl Workspace {
    pub(super) fn focus_tab(&self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(buffer) = self.panes[side]
            .editor
            .as_ref()
            .and_then(|d| d.buffer.as_ref())
        {
            w.focus(&buffer.state.focus_handle(cx), cx);
        } else {
            self.focus.focus(w, cx);
        }
    }

    pub(super) fn edit_file(
        &mut self,
        side: usize,
        row: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = &self.panes[side];
        let (Some(location), Some(item)) = (&tabs.location, tabs.rows.get(row)) else {
            return;
        };
        if item.kind != Kind::File {
            return self.warn("Select one file to edit", cx);
        }
        if let Some(index) = tabs.editor_index(location, &item.name) {
            return self.select_tab(side, index, false, w, cx);
        }
        let location = location.clone();
        let item = item.clone();
        if item.size > EDIT_LIMIT {
            return Self::item_details(location, item, w, cx);
        }
        self.new_tab(side, None, cx);
        let pane = &mut self.panes[side];
        pane.revision = uuid::Uuid::new_v4();
        pane.editor = Some(Box::new(Document::new(location, item)));
        self.load_editor(side, w, cx);
    }

    fn load_editor(&mut self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[side];
        let Some(doc) = &pane.editor else { return };
        if doc.saving || pane.loading.is_some() {
            return;
        }
        let location = doc.location.clone();
        let name = doc.item.name.clone();
        let ticket = pane.revision;
        let task = self.window_task(
            async move { location.read_text(&name).await },
            move |s, result, w, cx| {
                let tabs = &mut s.panes[side];
                let Some(index) = tabs.pages.iter().position(|p| p.revision == ticket) else {
                    return;
                };
                let active = s.active == side && index == tabs.index;
                let pane = &mut tabs.pages[index];
                pane.loading = None;
                let Some(doc) = &mut pane.editor else { return };
                match result {
                    Ok(Some(file)) => {
                        doc.item = file.entry().clone();
                        doc.buffer = Some(Buffer::new(file, &doc.item.name, side, w, cx));
                        doc.dirty = false;
                        if active && !w.has_active_dialog(cx) {
                            s.focus_tab(side, w, cx);
                        }
                    }
                    Ok(None) if doc.buffer.is_none() && active => {
                        let location = doc.location.clone();
                        let item = doc.item.clone();
                        s.select_tab(side, index, true, w, cx);
                        Self::item_details(location, item, w, cx);
                    }
                    Ok(None) => pane.error = Some("This file is not UTF-8 text.".into()),
                    Err(err) => pane.error = Some(error_message(&err)),
                }
            },
            w,
            cx,
        );
        let pane = &mut self.panes[side];
        pane.loading = Some(PendingRead { ticket, task });
        pane.error = None;
        cx.notify();
    }

    pub(super) fn reload_editor(&mut self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.panes[side].editor else {
            return;
        };
        if !doc.dirty {
            return self.load_editor(side, w, cx);
        }
        let revision = self.panes[side].revision;
        Self::confirm(
            "Reload file?",
            ("Reloading will discard your unsaved changes.", doc.path()),
            "Reload",
            true,
            w,
            cx,
            move |s, w, cx| {
                if s.panes[side].revision == revision {
                    s.load_editor(side, w, cx);
                }
            },
        );
    }

    pub(super) fn save_editor(
        &mut self,
        side: usize,
        after: AfterSave,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &self.panes[side];
        let Some(doc) = &pane.editor else { return };
        if !doc.dirty || doc.saving || pane.loading.is_some() {
            return;
        }
        if self.panes[1 - side].pages.iter().any(|page| {
            page.editor.as_ref().is_some_and(|other| {
                other.saving
                    && other.item.name == doc.item.name
                    && other.location.same_folder(&doc.location)
            })
        }) {
            return self.warn(
                "The other pane is saving this file. Wait for it to finish",
                cx,
            );
        }
        let Some(buffer) = &doc.buffer else { return };
        let revision = pane.revision;
        let location = doc.location.clone();
        let saved = buffer.saved.clone();
        let text = buffer.state.read(cx).text().clone();
        let Some(id) = self.begin_write(location.profile(), cx) else {
            return;
        };
        self.panes[side].editor.as_mut().unwrap().saving = true;
        self.panes[side].error = None;
        self.window_task(
            async move { saved.save(text.to_string()).await },
            move |s, result, w, cx| {
                s.writes.remove(&id);
                let Some(index) = s.panes[side]
                    .pages
                    .iter()
                    .position(|p| p.revision == revision)
                else {
                    return;
                };
                let pane = &mut s.panes[side].pages[index];
                let doc = pane.editor.as_mut().unwrap();
                doc.saving = false;
                match result {
                    Ok(file) => {
                        let buffer = doc.buffer.as_mut().unwrap();
                        doc.item = file.entry().clone();
                        doc.dirty = buffer.state.read(cx).text() != file.text();
                        buffer.saved = Arc::new(file);
                        let close = after != AfterSave::Stay && !doc.dirty;
                        s.refresh_folders(|folder| folder.same_folder(&location), cx);
                        if close {
                            s.select_tab(side, index, true, w, cx);
                            if after == AfterSave::Quit {
                                s.quit(w, cx);
                            }
                        }
                    }
                    Err(err) => {
                        pane.error = Some(format!("Couldn’t save. {}", error_message(&err)));
                        if after != AfterSave::Stay {
                            s.select_tab(side, index, false, w, cx);
                        }
                    }
                }
            },
            w,
            cx,
        );
        cx.notify();
    }
}

impl Buffer {
    fn new(
        file: TextFile,
        name: &str,
        side: usize,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let lang = language(name);
        let wrap = matches!(lang, "text" | "markdown");
        let state = cx.new(|cx| {
            EditorState::new(w, cx)
                .language(lang)
                .line_number(true)
                .searchable(true)
                .soft_wrap(wrap)
                .auto_close(lang != "text")
                .smart_indent(lang != "text")
                .active_line_only_when_focused(true)
                .default_value(file.text().to_owned())
        });
        cx.subscribe(&state, move |s, state, event: &InputEvent, cx| {
            match event {
                InputEvent::Change => {
                    let Some(doc) = s.panes[side]
                        .pages
                        .iter_mut()
                        .filter_map(|p| p.editor.as_mut())
                        .find(|d| d.buffer.as_ref().is_some_and(|b| b.state == state))
                    else {
                        return;
                    };
                    doc.dirty = state.read(cx).text() != doc.buffer.as_ref().unwrap().saved.text();
                }
                InputEvent::Focus => s.active = side,
                _ => return,
            }
            cx.notify();
        })
        .detach();
        let pairs = state.update(cx, |input, cx| {
            input.create_decorations_collection(vec![], cx)
        });
        let mut last = None;
        cx.observe(&state, move |_, state, cx| {
            let colors = tokens(cx).colors;
            let input = state.read(cx);
            let cursor = input.cursor();
            let position = (cursor, input.text().len());
            if last == Some(position) {
                return;
            }
            last = Some(position);
            let brackets = bracket_pair(input.text(), cursor)
                .into_iter()
                .flatten()
                .map(|pos| {
                    TextDecoration::new(
                        pos..pos + 1,
                        HighlightStyle {
                            color: Some(colors.accent),
                            background_color: Some(colors.selected),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            pairs.set(brackets, cx);
            cx.notify();
        })
        .detach();
        Self {
            state,
            saved: Arc::new(file),
            wrap,
        }
    }
}

fn bracket_pair(text: &Rope, cursor: usize) -> Option<[usize; 2]> {
    let pos = [cursor, cursor.saturating_sub(1)]
        .into_iter()
        .find(|&i| text.get_byte(i).is_some_and(|b| b"()[]{}".contains(&b)))?;
    let bracket = text.byte(pos);
    let (other, forward) = match bracket {
        b'(' => (b')', true),
        b')' => (b'(', false),
        b'[' => (b']', true),
        b']' => (b'[', false),
        b'{' => (b'}', true),
        _ => (b'{', false),
    };
    let mut bytes = text.bytes_at(pos + usize::from(forward));
    let mut depth = 1;
    // Limit synchronous work on cursor moves in large files.
    for distance in 1..=64 * 1024 {
        let b = if forward {
            bytes.next()?
        } else {
            bytes.prev()?
        };
        if b == bracket {
            depth += 1;
        }
        if b == other {
            depth -= 1;
            if depth == 0 {
                return Some(if forward {
                    [pos, pos + distance]
                } else {
                    [pos - distance, pos]
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{Rope, bracket_pair, language};
    #[test]
    fn languages_and_nested_brackets_use_byte_offsets() {
        assert_eq!(language("a.YML"), "yaml");
        assert_eq!(language("a.ts"), "typescript");
        assert_eq!(language("a.rs"), "rust");
        assert_eq!(language("README"), "text");
        let text = Rope::from("{雪{}}");
        assert_eq!(bracket_pair(&text, 0), Some([0, 6]));
        assert_eq!(bracket_pair(&text, 7), Some([0, 6]));
        assert_eq!(bracket_pair(&text, 4), Some([4, 5]));
        assert_eq!(bracket_pair(&Rope::from("("), 1), None);
    }
}
