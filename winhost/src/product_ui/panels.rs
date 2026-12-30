use super::*;
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;

impl Panel {
    pub(crate) fn rail(self) -> bool {
        matches!(
            self,
            Self::Later | Self::Bookmarks | Self::History | Self::Cleanup
        )
    }

    fn title(self) -> &'static str {
        match self {
            Self::Find => "Find in page",
            Self::Later => "Visit Later",
            Self::Bookmarks => "Bookmarks",
            Self::History => "History",
            Self::Cleanup => "Cleanup",
            Self::Overview => "Tab overview",
            Self::Resources => "Resources",
            Self::Palette => "Commands",
            Self::Settings => "Settings",
            Self::Edit => "Edit",
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Self::Later => "Save a link to revisit it later.",
            Self::Bookmarks => "Bookmarked pages will appear here.",
            Self::History => "No visits this session.",
            Self::Resources => "No open web pages match.",
            Self::Cleanup => "No cleanup suggestions.",
            _ => "No results",
        }
    }
}

impl Chrome {
    pub(super) fn placeholder(
        &mut self,
        info: &Placeholder,
        width: i32,
        bottom: i32,
        adding: bool,
    ) {
        let w = (width - 32).min(612);
        let x = (width - w) / 2;
        let button = |label: &str| {
            if label.is_empty() {
                0
            } else {
                (label.chars().count() as i32 * 8 + 36)
                    .clamp(116, 246)
                    .min(w - 36)
            }
        };
        let a = button(&info.primary);
        let b = if adding { 0 } else { button(&info.secondary) };
        let both = a > 0 && b > 0;
        let stack = both && a + b + 12 > w - 36;
        let h = (bottom - TOP - 24).min(if stack { 294 } else { 244 });
        let y = TOP + (bottom - TOP - h) / 2;
        let buttons = if stack {
            84
        } else if a + b > 0 {
            36
        } else {
            0
        };
        let actions = y + h - buttons - 22;
        let inset = if w < 370 { 10 } else { 30 };
        self.show(CARD, [x, y, w, h], "", 0);
        self.show(
            HEADLINE,
            [x + inset, y + 27, w - 2 * inset, 42],
            &info.title,
            0,
        );
        self.show(
            DETAIL,
            [x + inset, y + 77, w - 2 * inset, actions - y - 86],
            &info.detail,
            0,
        );
        let left = x + (w - a - b - if both { 12 } else { 0 }) / 2;
        if a > 0 {
            self.show(
                PRIMARY,
                [if stack { x + (w - a) / 2 } else { left }, actions, a, 36],
                &info.primary,
                0,
            );
        }
        if b > 0 {
            let right = if stack {
                x + (w - b) / 2
            } else {
                x + w - (left - x) - b
            };
            self.show(
                SECONDARY,
                [right, actions + if stack { 48 } else { 0 }, b, 36],
                &info.secondary,
                0,
            );
        }
    }

    pub(super) fn panel(&mut self, section: &Section, model: &Model, bottom: i32) {
        let mode = section.kind;
        if mode == Panel::Find {
            let w = self.size[0].min(482);
            let x = self.size[0] - w;
            let y = TOP + if model.panes.len() == 2 { HEADER } else { 0 };
            let label = section.items.first().map_or("", |row| row.label.as_str());
            self.show(PANEL_BOX, [x, y, w, 56], "", 0);
            self.show(QUERY_BOX, [x + 9, y + 10, w - 280, 35], "", 0);
            self.show(QUERY, [x + 16, y + 17, w - 295, 21], "", 0);
            self.show(COUNT, [x + w - 265, y + 13, 92, 30], label, 0);
            self.show(ORGANIZE, [x + w - 172, y + 12, 76, 32], "Previous", 0);
            self.show(ACCEPT, [x + w - 90, y + 12, 48, 32], "Next", 0);
            self.show(DISMISS, [x + w - 38, y + 12, 30, 32], "Close Find", 0);
            let field = self.hwnd(QUERY);
            if self
                .model
                .as_ref()
                .and_then(|m| m.panel.as_ref())
                .is_none_or(|p| p.kind != mode)
            {
                unsafe {
                    SendMessageW(
                        field,
                        EM_SETCUEBANNER,
                        1,
                        wide(mode.title()).as_ptr() as isize,
                    );
                    SetWindowTextW(field, wide(&section.query).as_ptr());
                }
            }
            return;
        }
        let rail = mode.rail();
        let width = self.size[0];
        let w = if rail { SIDEBAR } else { (width - 40).min(652) };
        let top = TOP
            + if !rail && model.panes.len() == 2 {
                HEADER
            } else {
                0
            };
        let available = bottom - top;
        let h = if rail {
            available
        } else {
            (available - 24).min(if mode == Panel::Edit { 236 } else { 536 })
        };
        let x = if rail { width - w } else { (width - w) / 2 };
        let y = top + (available - h) / 2;
        let left = x + 14;
        let inner = w - 28;
        self.show(PANEL_BOX, [x, y, w, h], "", flag(rail, ACTIVE));
        self.show(PANEL_TITLE, [left, y + 8, inner - 72, 30], mode.title(), 0);
        self.show(DISMISS, [x + w - 40, y + 8, 30, 30], "Close panel", 0);
        let mut cursor = y + 46;
        if rail {
            let label = if section.pinned {
                "Unpin library"
            } else {
                "Pin library"
            };
            self.show(
                PIN,
                [x + w - 74, y + 8, 30, 30],
                label,
                flag(section.pinned, ACTIVE),
            );
            let mut start = left;
            for (id, kind, label, size) in [
                (LATER, Panel::Later, "Later", 51),
                (BOOKMARKS, Panel::Bookmarks, "Bookmarks", 86),
                (HISTORY, Panel::History, "History", 66),
                (CLEANUP, Panel::Cleanup, "Cleanup", 77),
            ] {
                self.show(
                    id,
                    [start, cursor, size, 29],
                    label,
                    flag(kind == mode, ACTIVE),
                );
                start += size + 4;
            }
            cursor += 39;
        }
        let edit = mode == Panel::Edit;
        if edit {
            let prompt = section
                .items
                .first()
                .map(|item| item.label.as_str())
                .unwrap_or("Enter a value");
            self.show(EMPTY, [left, cursor, inner, 54], prompt, 0);
            cursor += 64;
        }
        if mode != Panel::Settings {
            let hint = if edit {
                "Value".to_owned()
            } else {
                format!("Search {}", mode.title().to_lowercase())
            };
            self.show(
                SEARCH,
                [left + 6, cursor + 5, 24, 24],
                &hint,
                flag(edit, ACTIVE),
            );
            self.show(QUERY, [left + 36, cursor + 7, inner - 46, 21], "", 0);
            self.show(QUERY_BOX, [left, cursor, inner, 34], "", 0);
            let old = self.model.as_ref().and_then(|m| m.panel.as_ref());
            let changed = old.is_none_or(|p| p.kind != mode);
            let query = self.hwnd(QUERY);
            if changed {
                unsafe {
                    SendMessageW(query, EM_SETCUEBANNER, 1, wide(&hint).as_ptr() as isize);
                }
            }
            if (changed || old.is_some_and(|p| p.query != section.query))
                && text(query) != section.query
            {
                unsafe {
                    SetWindowTextW(query, wide(&section.query).as_ptr());
                }
            }
            cursor += 44;
        }
        let mut floor = y + h - 46;
        if edit {
            self.show(ACCEPT, [x + w - 132, floor, 118, 32], "Apply", 0);
            return;
        }
        let links = matches!(mode, Panel::Later | Panel::Bookmarks);
        if links {
            let save = match (mode, model.bookmarked) {
                (Panel::Bookmarks, true) => "Remove bookmark",
                (Panel::Bookmarks, false) => "Bookmark page",
                _ => "Save current page",
            };
            self.show(
                SAVE,
                [left, floor, 150, 32],
                save,
                flag(model.url.is_empty(), DISABLED),
            );
            self.show(
                ADD_LINK,
                [left + 158, floor, inner - 158, 32],
                "Add link",
                0,
            );
            floor -= 40;
        }
        let cleanup = mode == Panel::Cleanup;
        let has_selection = self.sync_results(section);
        let row_action = flag(!has_selection, DISABLED);
        if !section.items.is_empty() {
            let action = match mode {
                Panel::Settings => "Change",
                Panel::Cleanup => "Save",
                Panel::Palette => "Run",
                _ => "Open",
            };
            if links || cleanup {
                self.show(ACCEPT, [left, floor, 92, 32], action, row_action);
                self.show(
                    ORGANIZE,
                    [left + 100, floor, 92, 32],
                    if cleanup { "Exclude" } else { "Organize" },
                    row_action,
                );
                self.show(
                    REMOVE,
                    [left + 200, floor, 92, 32],
                    if cleanup { "Dismiss" } else { "Remove" },
                    row_action,
                );
            } else if mode == Panel::Resources {
                self.show(
                    ORGANIZE,
                    [left + inner - 274, floor, 150, 32],
                    "Memory settings",
                    row_action,
                );
                self.show(
                    ACCEPT,
                    [left + inner - 116, floor, 116, 32],
                    "Select",
                    row_action,
                );
            } else {
                self.show(
                    ACCEPT,
                    [left + inner - 116, floor, 116, 32],
                    action,
                    row_action,
                );
            }
            let count = section.items.len();
            let label = format!(
                "{} {}",
                count,
                if count == 1 { "result" } else { "results" }
            );
            if floor - cursor >= 100 {
                self.show(COUNT, [left, cursor, inner, 18], &label, 0);
                cursor += 24;
            }
            self.show(RESULTS, [left, cursor, inner, floor - cursor - 10], "", 0);
        } else {
            let empty = if section.query.is_empty() {
                mode.empty()
            } else {
                "No matches"
            };
            self.show(EMPTY, [left, cursor, inner, floor - cursor + 28], empty, 0);
        }
    }

    fn sync_results(&self, section: &Section) -> bool {
        let old = self.model.as_ref().and_then(|m| m.panel.as_ref());
        let changed = old.is_none_or(|p| p.kind != section.kind || p.items != section.items);
        let list = self.hwnd(RESULTS);
        unsafe {
            let previous_index = usize::try_from(SendMessageW(list, LB_GETCURSEL, 0, 0)).ok();
            if changed {
                SendMessageW(list, LB_RESETCONTENT, 0, 0);
                for row in &section.items {
                    SendMessageW(list, LB_ADDSTRING, 0, wide(&row.label).as_ptr() as isize);
                }
            }
            if section.items.is_empty() {
                return false;
            }
            if changed
                || old.is_some_and(|p| p.selected != section.selected || p.query != section.query)
            {
                if let Some(selected) = resolve_selection(old, previous_index, section) {
                    SendMessageW(list, LB_SETCURSEL, selected, 0);
                    true
                } else {
                    SendMessageW(list, LB_SETCURSEL, usize::MAX, 0);
                    false
                }
            } else {
                previous_index.is_some_and(|row| row < section.items.len())
            }
        }
    }

    pub(super) fn sync_row_actions(&mut self) {
        if self
            .model
            .as_ref()
            .and_then(|m| m.panel.as_ref())
            .is_none_or(|p| matches!(p.kind, Panel::Edit | Panel::Find))
        {
            return;
        }
        let disabled = self.selected().is_none();
        for id in [ACCEPT, ORGANIZE, REMOVE] {
            let child = &mut self.children[id - LIBRARY];
            if child.placed {
                child.set_disabled(disabled);
            }
        }
    }

    pub(super) fn selected(&self) -> Option<String> {
        let section = self.model.as_ref()?.panel.as_ref()?;
        if section.kind == Panel::Edit {
            return section.items.first().map(|item| item.id.clone());
        }
        let row = usize::try_from(unsafe { SendMessageW(self.hwnd(RESULTS), LB_GETCURSEL, 0, 0) })
            .ok()?;
        section.items.get(row).map(|item| item.id.clone())
    }
}

fn resolve_selection(
    old: Option<&Section>,
    previous_index: Option<usize>,
    section: &Section,
) -> Option<usize> {
    if section.items.is_empty() {
        return None;
    }
    let Some(previous) = old else {
        return Some(section.selected.min(section.items.len() - 1));
    };
    if previous.kind != section.kind || previous.query != section.query || previous.items.is_empty()
    {
        return Some(section.selected.min(section.items.len() - 1));
    }
    let selected_id = previous_index
        .and_then(|index| previous.items.get(index))
        .map(|item| item.id.as_str())?;
    section.items.iter().position(|item| item.id == selected_id)
}
