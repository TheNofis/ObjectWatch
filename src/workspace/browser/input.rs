use super::*;

impl Workspace {
    pub(super) fn go_back(&mut self, side: usize, cx: &mut Context<Self>) {
        if let Some(loc) = self.panes[side].back.pop() {
            self.panes[side].location = None;
            self.navigate(side, loc, cx)
        }
    }
    pub(super) fn up(&mut self, side: usize, cx: &mut Context<Self>) {
        if let Some(parent) = self.panes[side]
            .location
            .as_ref()
            .and_then(Location::parent)
        {
            self.navigate(side, parent, cx);
        }
    }

    pub(super) fn select(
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

    pub(super) fn enter(
        &mut self,
        side: usize,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &self.panes[side];
        let (Some(location), Some(entry)) = (&pane.location, pane.rows.get(row)) else {
            return;
        };
        if entry.kind == Kind::File {
            self.edit_file(side, row, window, cx);
        } else {
            match location.child(&entry.name) {
                Ok(child) => self.navigate(side, child, cx),
                Err(e) => self.error(e, cx),
            }
        }
    }
    pub(in crate::workspace) fn key(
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
            "b" if modifiers.secondary(cx) => self.sidebar = !self.sidebar,
            "t" if modifiers.secondary(cx) => {
                let current = pane
                    .location
                    .clone()
                    .or_else(|| pane.editor.as_ref().map(|d| d.location.clone()));
                self.new_tab(side, current, cx);
                self.focus.focus(window, cx)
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
            "s" if modifiers.secondary(cx) && pane.editor.is_some() => {
                self.save_editor(side, editor::AfterSave::Stay, window, cx)
            }
            "r" if modifiers.secondary(cx) && pane.editor.is_some() => {
                self.reload_editor(side, window, cx)
            }
            "f3" => self.details(window, cx),
            _ if pane.editor.is_some() => return,
            "a" if modifiers.secondary(cx) => pane.selected = (0..pane.rows.len()).collect(),
            "r" if modifiers.secondary(cx) => self.reload(side, cx),
            "f" if modifiers.secondary(cx) => self.filter(side, window, cx),
            "l" if modifiers.secondary(cx) => self.address(side, window, cx),
            "n" if modifiers.secondary(cx) => self.create(window, cx),
            "tab" if self.focus.is_focused(window) => {
                self.active = 1 - side;
                self.focus_tab(self.active, window, cx);
            }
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
            "f4" => {
                if pane.selected.len() != 1 {
                    return self.warn("Select one file to edit", cx);
                }
                let row = *pane.selected.first().unwrap();
                self.edit_file(side, row, window, cx)
            }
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
}
