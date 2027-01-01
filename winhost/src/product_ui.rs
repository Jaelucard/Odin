use windows_sys::Win32::Foundation::RECT;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Find,
    FindStep(i32),
    LinkAt(i32, i32, bool),
    New,
    ReopenClosed,
    Close,
    ClosePane,
    Group,
    Reorder(i32),
    Back,
    Forward,
    Reload,
    Location(String),
    FocusAddress,
    Bookmark,
    Save,
    Menu,
    ContextMenu,
    TabMenu(String),
    Projects,
    Overview,
    Palette,
    Cancel,
    Dismiss,
    Split,
    Pane,
    Select(String),
    DropTab(String, String),
    Divider(i32),
    Library,
    History,
    Info,
    Settings,
    Panel(Panel),
    Filter(String),
    Activate(String),
    Remove(String),
    Edit(String),
    TogglePinned,
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Find,
    Later,
    Bookmarks,
    History,
    Cleanup,
    Resources,
    Overview,
    Palette,
    Settings,
    Edit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowItem {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub kind: Panel,
    pub query: String,
    pub items: Vec<RowItem>,
    pub selected: usize,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub active: bool,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placeholder {
    pub title: String,
    pub detail: String,
    pub primary: String,
    pub secondary: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub project: String,
    pub tabs: Vec<Item>,
    pub minimum_tab_width: i32,
    pub url: String,
    pub bookmarked: bool,
    pub status: String,
    pub has_notice: bool,
    pub status_retry: bool,
    pub panel: Option<Section>,
    pub placeholder: Option<Placeholder>,
    pub panes: Vec<Item>,
    pub ratio: f64,
}

#[derive(Clone, Default)]
pub struct Regions {
    pub panes: Vec<(String, RECT)>,
    pub divider: Option<RECT>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAnchor {
    Point(i32, i32),
    More,
    Projects,
    Split,
    Address,
    Query,
    Accept,
    Organize,
    Tab(String),
    Context,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub checked: bool,
}

impl MenuItem {
    pub fn plain(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            checked: false,
        }
    }

    pub fn marked(label: impl Into<String>, checked: bool) -> Self {
        Self {
            label: label.into(),
            checked,
        }
    }
}

mod a11y;
mod controls;
mod paint;
mod panels;
#[cfg(test)]
mod tests;

use self::controls::{controls, field, text, Control, Fonts};
pub use self::paint::{background, divider_grip, message};
use crate::window::wide;
use odin_shell::Layout;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const LIBRARY: usize = 100;
const PROJECTS: usize = 101;
const PREVIOUS: usize = 102;
const FIRST_TAB: usize = 103;
const LAST_TAB: usize = 134;
const CLOSE: usize = 135;
const NEXT: usize = 136;
const NEW: usize = 137;
const OVERVIEW: usize = 138;
const BACK: usize = 139;
const FORWARD: usize = 140;
const RELOAD: usize = 141;
const LOCATION: usize = 142;
const ADDRESS: usize = 143;
const BOOKMARK: usize = 144;
const SPLIT: usize = 145;
const MORE: usize = 146;
const ADDRESS_BOX: usize = 147;
const BAR: usize = 148;
const STRIP: usize = 149;
const PANEL_TITLE: usize = 150;
const PIN: usize = 151;
const DISMISS: usize = 152;
const LATER: usize = 153;
const BOOKMARKS: usize = 154;
const HISTORY: usize = 155;
const CLEANUP: usize = 156;
const SEARCH: usize = 157;
const QUERY: usize = 158;
const QUERY_BOX: usize = 159;
const SAVE: usize = 160;
const ADD_LINK: usize = 161;
const COUNT: usize = 162;
const RESULTS: usize = 163;
const EMPTY: usize = 164;
const ACCEPT: usize = 165;
const ORGANIZE: usize = 166;
const REMOVE: usize = 167;
const PANEL_BOX: usize = 168;
const LEFT: usize = 169;
const RIGHT: usize = 170;
const HEADLINE: usize = 171;
const DETAIL: usize = 172;
const PRIMARY: usize = 173;
const SECONDARY: usize = 174;
const CARD: usize = 175;
const STATUS: usize = 176;

const HOT: isize = 1;
const ACTIVE: isize = 2;
const PINNED: isize = 4;
const LINKED: isize = 8;
const DISABLED: isize = 16;
const TOP: i32 = 80;
const HEADER: i32 = 34;
const SIDEBAR: i32 = 320;

impl Model {
    fn active_tab(&self) -> Option<&str> {
        self.tabs
            .iter()
            .find(|tab| tab.active)
            .map(|tab| tab.id.as_str())
    }
}

pub struct Chrome {
    parent: HWND,
    children: Vec<Control>,
    fonts: Fonts,
    scale: f32,
    size: [i32; 2],
    pixels: [i32; 2],
    model: Option<Model>,
    regions: Regions,
    active_tab: Option<(usize, String)>,
    last_status: String,
}

impl Chrome {
    pub fn new(parent: HWND) -> Result<Self, String> {
        Ok(Self {
            parent,
            children: controls(parent)?,
            fonts: Fonts::default(),
            scale: 0.0,
            size: [0; 2],
            pixels: [0; 2],
            model: None,
            regions: Regions::default(),
            active_tab: None,
            last_status: String::new(),
        })
    }

    fn hwnd(&self, id: usize) -> HWND {
        self.children[id - LIBRARY].hwnd
    }

    fn px(&self, logical: i32) -> i32 {
        (logical as f32 * self.scale).round() as i32
    }

    fn show(&mut self, id: usize, [x, y, w, h]: [i32; 4], label: &str, flags: isize) {
        if w <= 0 || h <= 0 {
            return;
        }
        let right = if x + w == self.size[0] {
            self.pixels[0]
        } else {
            self.px(x + w)
        };
        let bottom = if y + h == self.size[1] {
            self.pixels[1]
        } else {
            self.px(y + h)
        };
        let bounds = [self.px(x), self.px(y), right, bottom];
        let style = flags | ((self.px(96) as isize) << 8);
        self.children[id - LIBRARY].place(bounds, label, style);
    }

    #[cfg(test)]
    pub fn update(&mut self, model: &Model, width: i32, height: i32, scale: f32) -> Regions {
        self.sync(model, width, height, scale).0
    }

    pub fn sync(&mut self, model: &Model, width: i32, height: i32, scale: f32) -> (Regions, bool) {
        let switched = self
            .model
            .as_ref()
            .is_some_and(|old| old.active_tab() != model.active_tab());
        if switched {
            crate::window::clear_retained_child(self.hwnd(ADDRESS));
        }
        if (switched || !self.preserving_address()) && self.address() != model.url {
            unsafe {
                SetWindowTextW(self.hwnd(ADDRESS), wide(&model.url).as_ptr());
            }
        }
        if self.model.as_ref() == Some(model)
            && self.pixels == [width, height]
            && self.scale == scale
        {
            return (self.regions.clone(), false);
        }
        let had_model = self.model.is_some();
        if scale != self.scale {
            self.scale = scale;
            self.fonts = Fonts::new(scale, &self.children);
        }
        self.pixels = [width, height];
        let logical = |n: i32| (n as f32 / scale).round() as i32;
        self.size = [logical(width), logical(height)];
        for child in &mut self.children {
            child.placed = false;
        }
        let rail = model
            .panel
            .as_ref()
            .is_some_and(|section| section.kind.rail());
        self.toolbar(model, rail);
        let [w, h] = self.size;
        let bottom = if model.status.is_empty() {
            self.children[STATUS - LIBRARY].clear_label();
            h
        } else {
            h - 26
        };
        self.show(
            STATUS,
            [0, bottom, w, h - bottom],
            &model.status,
            flag(model.status_retry, ACTIVE),
        );
        let layout = Layout::new(
            f64::from(width) / f64::from(scale),
            model.panes.len() == 2,
            model.ratio,
            rail,
        );
        self.regions = self.content(model, layout, bottom);
        if let Some(section) = &model.panel {
            self.panel(section, model, bottom);
        }
        for child in &mut self.children {
            child.hide_unused();
        }
        self.notify_a11y(model, had_model);
        self.model = Some(model.clone());
        (self.regions.clone(), true)
    }

    fn notify_a11y(&mut self, model: &Model, had_model: bool) {
        let current_active = self.children[FIRST_TAB - LIBRARY..=LAST_TAB - LIBRARY]
            .iter()
            .enumerate()
            .find(|(_, child)| child.placed && child.flags & ACTIVE != 0)
            .map(|(offset, child)| (FIRST_TAB + offset, child.tab.clone()));
        if had_model && current_active != self.active_tab {
            if let Some((old_id, _)) = &self.active_tab {
                if current_active.as_ref().map(|(id, _)| *id) != Some(*old_id)
                    && self.children[*old_id - LIBRARY].placed
                {
                    a11y::notify_state_change(self.hwnd(*old_id));
                }
            }
            if let Some((new_id, _)) = &current_active {
                let hwnd = self.hwnd(*new_id);
                a11y::notify_state_change(hwnd);
                a11y::notify_selection(hwnd);
            }
        }
        self.active_tab = current_active;
        if model.status != self.last_status {
            self.last_status.clone_from(&model.status);
            if !model.status.is_empty() {
                a11y::notify_status(self.hwnd(STATUS));
            }
        }
    }

    pub fn menu_anchor(&self, anchor: &MenuAnchor) -> Option<(HWND, bool)> {
        let placed = |id: usize| {
            self.children
                .get(id.checked_sub(LIBRARY)?)
                .filter(|child| child.placed)
                .map(|child| child.hwnd)
        };
        match anchor {
            MenuAnchor::More => placed(MORE).map(|h| (h, true)),
            MenuAnchor::Projects => placed(PROJECTS).map(|h| (h, false)),
            MenuAnchor::Split => placed(SPLIT).map(|h| (h, true)),
            MenuAnchor::Address => placed(ADDRESS_BOX)
                .or_else(|| placed(ADDRESS))
                .map(|h| (h, false)),
            MenuAnchor::Query => placed(QUERY_BOX)
                .or_else(|| placed(ACCEPT))
                .or_else(|| placed(PANEL_BOX))
                .or_else(|| placed(MORE))
                .map(|h| (h, false)),
            MenuAnchor::Accept => placed(ACCEPT)
                .or_else(|| placed(RESULTS))
                .or_else(|| placed(MORE))
                .map(|h| (h, false)),
            MenuAnchor::Organize => placed(ORGANIZE)
                .or_else(|| placed(RESULTS))
                .or_else(|| placed(MORE))
                .map(|h| (h, false)),
            MenuAnchor::Tab(id) => self.children[FIRST_TAB - LIBRARY..=LAST_TAB - LIBRARY]
                .iter()
                .find(|child| child.placed && child.tab == *id)
                .map(|child| (child.hwnd, false))
                .or_else(|| placed(MORE).map(|h| (h, true))),
            MenuAnchor::Point(_, _) => None,
            MenuAnchor::Context => {
                let focused = unsafe { GetFocus() };
                if !focused.is_null() {
                    let ctrl = unsafe { GetDlgCtrlID(focused) } as usize;
                    if let Some(child) = ctrl
                        .checked_sub(LIBRARY)
                        .and_then(|idx| self.children.get(idx))
                        .filter(|child| child.placed && child.hwnd == focused)
                    {
                        if (FIRST_TAB..=LAST_TAB).contains(&ctrl)
                            || matches!(ctrl, PROJECTS | SPLIT | MORE)
                        {
                            return Some((child.hwnd, matches!(ctrl, SPLIT | MORE)));
                        }
                    }
                }
                placed(MORE).map(|h| (h, true))
            }
        }
    }

    fn toolbar(&mut self, model: &Model, rail: bool) {
        let w = self.size[0];
        let compact = w < 850;
        let project = if model.project.is_empty() {
            "Workspace"
        } else {
            &model.project
        };
        let library = if compact { 36 } else { 111 };
        let workspace = if compact { 128 } else { 178 };
        self.show(
            LIBRARY,
            [10, 6, library, 28],
            "Visit Later",
            flag(rail, ACTIVE),
        );
        self.show(PROJECTS, [18 + library, 6, workspace, 28], project, 0);
        self.tabs(model, 26 + library + workspace, w - 80);
        self.show(NEW, [w - 74, 4, 32, 32], "New tab", 0);
        self.show(
            OVERVIEW,
            [w - 38, 4, 32, 32],
            "Tab overview",
            flag(
                model
                    .panel
                    .as_ref()
                    .is_some_and(|p| p.kind == Panel::Overview),
                ACTIVE,
            ),
        );
        let inactive = flag(model.panes.is_empty(), DISABLED);
        for (id, label) in [(BACK, "Back"), (FORWARD, "Forward"), (RELOAD, "Reload")] {
            self.show(
                id,
                [6 + 32 * (id - BACK) as i32, 44, 32, 32],
                label,
                inactive,
            );
        }
        let bookmarked = if model.bookmarked {
            "Remove bookmark"
        } else {
            "Bookmark this page"
        };
        self.show(LOCATION, [110, 48, 24, 24], "Address", 0);
        self.show(ADDRESS, [140, 50, w - 252, 21], "", 0);
        self.show(
            BOOKMARK,
            [w - 108, 48, 26, 24],
            bookmarked,
            flag(model.bookmarked, ACTIVE) | inactive,
        );
        self.show(ADDRESS_BOX, [106, 45, w - 184, 30], "", 0);
        self.show(
            SPLIT,
            [w - 74, 44, 32, 32],
            "Split view",
            flag(model.panes.len() == 2, ACTIVE),
        );
        self.show(MORE, [w - 38, 44, 32, 32], "More commands", 0);
        self.show(BAR, [0, 40, w, 40], "", 0);
        self.show(STRIP, [0, 0, w, 40], "", 0);
    }

    fn tabs(&mut self, model: &Model, mut x: i32, mut end: i32) {
        let total = model.tabs.len();
        if total == 0 {
            return;
        }
        let active = model.tabs.iter().position(|item| item.active).unwrap_or(0);
        let capacity = LAST_TAB - FIRST_TAB + 1;
        let minimum = model.minimum_tab_width.clamp(120, 160);
        let slots = |width: i32| (1 + (width - 184).max(0) / minimum) as usize;
        if total > capacity.min(slots(end - x)) {
            self.show(PREVIOUS, [x, 5, 26, 30], "Previous tab", 0);
            self.show(NEXT, [end - 26, 5, 26, 30], "Next tab", 0);
            x += 28;
            end -= 28;
        }
        let count = slots(end - x).min(total).min(capacity);
        let start = active.saturating_sub(count / 2).min(total - count);
        let others = count as i32 - 1;
        let max_width = if model.panes.len() == 2 { 420 } else { 214 };
        let current_width = (end - x - others * minimum).min(max_width);
        let other_width = ((end - x - current_width) / others.max(1)).min(184);
        for (slot, tab) in model.tabs[start..start + count].iter().enumerate() {
            let id = FIRST_TAB + slot;
            let selected = start + slot == active;
            let flags = flag(selected, ACTIVE)
                | flag(tab.pinned, PINNED)
                | flag(selected && model.panes.len() == 2, LINKED);
            let step = if selected { current_width } else { other_width };
            let width = step - 4 - if selected { 29 } else { 0 };
            let label = if tab.title.is_empty() {
                "New tab"
            } else {
                &tab.title
            };
            self.show(id, [x, 5, width, 34], label, flags);
            let child = &mut self.children[id - LIBRARY];
            child.tab.clone_from(&tab.id);
            if selected {
                self.show(CLOSE, [x + width, 5, 29, 34], "Close tab", 0);
            }
            x += step;
        }
    }

    fn content(&mut self, model: &Model, layout: Layout, bottom: i32) -> Regions {
        let mut regions = Regions::default();
        let rail = layout.overlay || layout.sidebar > 0.0;
        let visible = self.size[0] - if rail { SIDEBAR } else { 0 };
        if let Some(info) = &model.placeholder {
            if model.panel.is_none() || rail {
                let adding = model
                    .panel
                    .as_ref()
                    .is_some_and(|p| matches!(p.kind, Panel::Later | Panel::Bookmarks));
                self.placeholder(info, visible, bottom, adding);
            }
            return regions;
        }
        let split = model.panes.len() == 2;
        let top = self.px(TOP + if split { HEADER } else { 0 });
        let end = self.pixels[0] - self.px(layout.sidebar as i32);
        let floor = if bottom == self.size[1] {
            self.pixels[1]
        } else {
            self.px(bottom)
        };
        let area = |left, right| RECT {
            left,
            top,
            right,
            bottom: floor.max(top + 1),
        };
        let active = model.panes.iter().position(|pane| pane.active).unwrap_or(0);
        if split {
            let edge = layout.left.round() as i32;
            let compact = layout.collapsed || (layout.overlay && visible - edge < 140);
            let first = if compact { visible / 2 } else { edge };
            let second = first + if compact { 2 } else { Layout::DIVIDER as i32 };
            self.show(
                LEFT,
                [0, TOP, first, HEADER],
                &model.panes[0].title,
                flag(active == 0, ACTIVE),
            );
            self.show(
                RIGHT,
                [second, TOP, visible - second, HEADER],
                &model.panes[1].title,
                flag(active == 1, ACTIVE),
            );
        }
        if split && !layout.collapsed {
            let left = (layout.left * f64::from(self.scale)).round() as i32;
            let right = ((layout.left + Layout::DIVIDER) * f64::from(self.scale)).round() as i32;
            regions.divider = Some(area(left, right));
            regions
                .panes
                .push((model.panes[0].id.clone(), area(0, left)));
            regions
                .panes
                .push((model.panes[1].id.clone(), area(right, end)));
        } else if let Some(pane) = model.panes.get(active) {
            regions.panes.push((pane.id.clone(), area(0, end)));
        }
        regions
    }

    pub fn tab_key(&self, hwnd: HWND) -> Option<String> {
        let id = unsafe { GetDlgCtrlID(hwnd) } as usize;
        if !(FIRST_TAB..=LAST_TAB).contains(&id) || hwnd != self.hwnd(id) {
            return None;
        }
        let child = &self.children[id - LIBRARY];
        child.interactive().then(|| child.tab.clone())
    }

    pub fn command(&mut self, wp: usize) -> Option<Command> {
        let id = wp & 0xffff;
        let event = (wp >> 16) as u32;
        let child = self.children.get(id.checked_sub(LIBRARY)?)?;
        if !child.interactive() {
            return None;
        }
        let model = self.model.as_ref()?;
        if id == ADDRESS
            && event == EN_KILLFOCUS
            && !self.preserving_address()
            && self.address() != model.url
        {
            unsafe {
                SetWindowTextW(child.hwnd, wide(&model.url).as_ptr());
            }
        }
        if id == QUERY && event == EN_CHANGE {
            let query = text(child.hwnd);
            return (query != model.panel.as_ref()?.query).then_some(Command::Filter(query));
        }
        if id == RESULTS && event == LBN_SELCHANGE {
            self.sync_row_actions();
            return None;
        }
        if id == RESULTS && event == LBN_DBLCLK {
            return self.selected().map(Command::Activate);
        }
        if event != BN_CLICKED {
            return None;
        }
        Some(match id {
            LIBRARY | OVERVIEW if child.flags & ACTIVE != 0 => Command::Cancel,
            LIBRARY => Command::Library,
            PROJECTS => Command::Projects,
            FIRST_TAB..=LAST_TAB => Command::Select(child.tab.clone()),
            PREVIOUS | NEXT => {
                let n = model.tabs.len();
                let current = model.tabs.iter().position(|t| t.active)?;
                let offset = if id == NEXT { 1 } else { n - 1 };
                Command::Select(model.tabs[(current + offset) % n].id.clone())
            }
            CLOSE => Command::Close,
            NEW => Command::New,
            OVERVIEW => Command::Overview,
            BACK => Command::Back,
            FORWARD => Command::Forward,
            RELOAD => Command::Reload,
            LOCATION | ADDRESS_BOX => Command::FocusAddress,
            SEARCH | QUERY_BOX => {
                self.focus_panel();
                return None;
            }
            BOOKMARK => Command::Bookmark,
            SPLIT => Command::Split,
            MORE => Command::Menu,
            PIN => Command::TogglePinned,
            DISMISS => Command::Cancel,
            LATER => Command::Panel(Panel::Later),
            BOOKMARKS => Command::Panel(Panel::Bookmarks),
            HISTORY => Command::Panel(Panel::History),
            CLEANUP => Command::Panel(Panel::Cleanup),
            SAVE if model.panel.as_ref()?.kind == Panel::Bookmarks => Command::Bookmark,
            SAVE => Command::Save,
            ADD_LINK | SECONDARY => Command::Secondary,
            PRIMARY => Command::Primary,
            ACCEPT | ORGANIZE if model.panel.as_ref()?.kind == Panel::Find => {
                Command::FindStep(if id == ACCEPT { 1 } else { -1 })
            }
            ACCEPT => Command::Activate(self.selected()?),
            ORGANIZE => Command::Edit(self.selected()?),
            REMOVE => Command::Remove(self.selected()?),
            STATUS if model.status_retry => Command::Reload,
            LEFT | RIGHT if !model.panes.get(id - LEFT)?.active => Command::Pane,
            _ => return None,
        })
    }

    fn escape_command(&self, hwnd: HWND) -> Option<Command> {
        let id = unsafe { GetDlgCtrlID(hwnd) } as usize;
        if (LIBRARY..=STATUS).contains(&id) && self.hwnd(id) == hwnd {
            return Some(Command::Dismiss);
        }
        let model = self.model.as_ref()?;
        if model
            .panel
            .as_ref()
            .is_some_and(|panel| !panel.kind.rail() || !panel.pinned)
            || self.editing_address()
            || model.has_notice
        {
            return Some(Command::Dismiss);
        }
        None
    }

    pub fn key(&mut self, hwnd: HWND, vk: u16, mods: u32) -> Option<Command> {
        if matches!(mods, 0 | 1)
            && (vk == VK_F3 || (vk == VK_RETURN && hwnd == self.hwnd(QUERY)))
            && self
                .model
                .as_ref()?
                .panel
                .as_ref()
                .is_some_and(|p| p.kind == Panel::Find)
        {
            return Some(Command::FindStep(if mods == 1 { -1 } else { 1 }));
        }
        if mods != 0 {
            return None;
        }
        if vk == VK_ESCAPE {
            return self.escape_command(hwnd);
        }
        let id = unsafe { GetDlgCtrlID(hwnd) } as usize;
        if !(LIBRARY..=STATUS).contains(&id) || self.hwnd(id) != hwnd {
            return None;
        }
        match vk {
            VK_RETURN if id == ADDRESS => Some(Command::Location(self.address())),
            VK_RETURN if matches!(id, QUERY | RESULTS) => {
                self.sync_row_actions();
                self.command(ACCEPT)
            }
            VK_RETURN => self.command(id),
            VK_DELETE if id == RESULTS => {
                self.sync_row_actions();
                self.command(REMOVE)
            }
            VK_F2 if id == RESULTS => {
                self.sync_row_actions();
                self.command(ORGANIZE)
            }
            VK_LEFT | VK_RIGHT if matches!(id, LEFT | RIGHT) => {
                self.command(if vk == VK_LEFT { LEFT } else { RIGHT })
            }
            VK_LEFT | VK_RIGHT if (LATER..=CLEANUP).contains(&id) => {
                let offset = if vk == VK_LEFT { 3 } else { 1 };
                self.command(LATER + (id - LATER + offset) % 4)
            }
            VK_LEFT | VK_RIGHT if (FIRST_TAB..=LAST_TAB).contains(&id) => {
                let tabs = &self.model.as_ref()?.tabs;
                let current = tabs
                    .iter()
                    .position(|t| t.id == self.children[id - LIBRARY].tab)?;
                let offset = if vk == VK_RIGHT { 1 } else { tabs.len() - 1 };
                Some(Command::Select(
                    tabs[(current + offset) % tabs.len()].id.clone(),
                ))
            }
            _ => None,
        }
    }

    pub fn focus_address(&self, prefill: Option<&str>) {
        let edit = self.hwnd(ADDRESS);
        if let Some(url) = prefill {
            unsafe {
                SetWindowTextW(edit, wide(url).as_ptr());
            }
        }
        crate::window::note_focus(self.parent, edit);
        field(edit);
    }

    pub fn editing_address(&self) -> bool {
        unsafe { GetFocus() == self.hwnd(ADDRESS) }
    }

    fn preserving_address(&self) -> bool {
        self.editing_address() || crate::window::is_retained_child(self.parent, self.hwnd(ADDRESS))
    }

    pub fn address(&self) -> String {
        text(self.hwnd(ADDRESS))
    }

    pub fn focus_panel(&self) {
        if self.children[QUERY - LIBRARY].interactive() {
            let target = self.hwnd(QUERY);
            crate::window::note_focus(self.parent, target);
            field(target);
        } else if self.children[RESULTS - LIBRARY].interactive() {
            let target = self.hwnd(RESULTS);
            crate::window::note_focus(self.parent, target);
            unsafe {
                SetFocus(target);
            }
        } else {
            crate::window::clear_focus(self.parent);
        }
    }

    pub fn strip_title(&self) -> String {
        self.children[FIRST_TAB - LIBRARY..=LAST_TAB - LIBRARY]
            .iter()
            .find(|item| item.placed && item.flags & ACTIVE != 0)
            .map(|item| text(item.hwnd))
            .unwrap_or_default()
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        for child in &self.children {
            a11y::clear_control(child.hwnd);
        }
        a11y::detach();
    }
}

fn flag(on: bool, value: isize) -> isize {
    if on {
        value
    } else {
        0
    }
}
