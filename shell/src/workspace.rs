use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pin {
    #[default]
    None,
    Project,
    Profile,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub pages: Vec<String>,
    pub active: String,
    pub group: Option<String>,
    pub pin: Pin,
    pub ratio: f64,
}

impl Tab {
    pub fn new(id: String) -> Self {
        Self {
            pages: vec![id.clone()],
            active: id,
            group: None,
            pin: Pin::None,
            ratio: 0.5,
        }
    }

    pub fn split(&self) -> bool {
        self.pages.len() == 2
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub selected: Option<String>,
    pub folded: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Open {
        id: String,
    },
    Select {
        id: String,
    },
    Cycle {
        delta: i32,
    },
    Close {
        id: String,
        whole: bool,
    },
    Split {
        id: String,
    },
    Unlink,
    Reorder {
        id: String,
        delta: i32,
    },
    Group {
        id: String,
        group: Option<String>,
    },
    Pin {
        id: String,
        pin: Pin,
    },
    Ratio {
        ratio: f64,
    },
    Fold {
        group: String,
    },
    SelectIndex {
        index: usize,
    },
    RenameGroup {
        group: String,
        replacement: Option<String>,
    },
    DropTab {
        id: String,
        target: String,
    },
}

fn group_name(value: &str) -> Option<String> {
    let text: String = value.trim().chars().take(48).collect();
    let name = text.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

impl Workspace {
    pub fn active(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn current(&self) -> Option<&Tab> {
        let id = self.active()?;
        self.tabs.iter().find(|tab| tab.active == id)
    }

    pub fn peer(&self) -> Option<&str> {
        let tab = self.current()?;
        tab.pages
            .iter()
            .find(|page| **page != tab.active)
            .map(String::as_str)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut pages = BTreeSet::new();
        let mut groups = BTreeSet::new();
        let mut previous = None;
        let mut unpinned = false;
        for tab in &self.tabs {
            if !(1..=2).contains(&tab.pages.len()) || !tab.pages.contains(&tab.active) {
                return Err("A tab requires one or two pages and an active pane".into());
            }
            if tab
                .pages
                .iter()
                .any(|id| id.trim().is_empty() || id.contains('\0') || !pages.insert(id))
            {
                return Err("Empty or duplicate page identity".into());
            }
            if !(0.0..=1.0).contains(&tab.ratio) {
                return Err("Invalid divider position".into());
            }
            if tab.pin != Pin::None && (unpinned || tab.group.is_some()) {
                return Err("Pinned tabs must lead the workspace and have no group".into());
            }
            unpinned |= tab.pin == Pin::None;
            if let Some(group) = &tab.group {
                if group_name(group).as_ref() != Some(group) || group.contains('\0') {
                    return Err("Invalid group name".into());
                }
                if previous != Some(group) && !groups.insert(group) {
                    return Err("Group is not contiguous".into());
                }
            }
            previous = tab.group.as_ref();
        }
        if self.folded.iter().any(|name| !groups.contains(name)) {
            return Err("Unknown folded group".into());
        }
        if self.selected.is_none() != self.tabs.is_empty()
            || self.selected.is_some() && self.current().is_none()
        {
            return Err("Missing or inactive selection".into());
        }
        Ok(())
    }

    pub fn apply(&mut self, action: Action) -> Result<(), String> {
        self.validate()?;
        let mut next = self.clone();
        next.reduce(action)?;
        next.folded.retain(|group| {
            next.tabs
                .iter()
                .any(|tab| tab.group.as_ref() == Some(group))
        });
        next.validate()?;
        *self = next;
        Ok(())
    }

    pub fn transfer(&self, destination: &Self, id: &str) -> Result<(Self, Self), String> {
        self.validate()?;
        destination.validate()?;
        let tab = &self.tabs[self.index(id)?];
        if tab.split() {
            return Err("Unlink the panes before moving this tab.".into());
        }
        let mut source = self.clone();
        let mut target = destination.clone();
        source.apply(Action::Close {
            id: id.into(),
            whole: true,
        })?;
        target.apply(Action::Open { id: id.into() })?;
        if tab.pin != Pin::None {
            target.apply(Action::Pin {
                id: id.into(),
                pin: tab.pin,
            })?;
        }
        if let Some(current) = &destination.selected {
            target.apply(Action::Select {
                id: current.clone(),
            })?;
        }
        Ok((source, target))
    }

    fn rename_group(&mut self, group: String, replacement: Option<String>) -> Result<(), String> {
        if !self.tabs.iter().any(|t| t.group.as_ref() == Some(&group)) {
            return Err("Unknown group".into());
        }
        let next = if let Some(name) = replacement {
            let name = group_name(&name).ok_or("Enter a group name.")?;
            if self.tabs.iter().any(|t| t.group.as_ref() == Some(&name)) {
                return Err("That group name is already in use.".into());
            }
            Some(name)
        } else {
            None
        };
        for tab in self
            .tabs
            .iter_mut()
            .filter(|t| t.group.as_ref() == Some(&group))
        {
            tab.group.clone_from(&next);
        }
        if self.folded.remove(&group) {
            if let Some(name) = next {
                self.folded.insert(name);
            }
        }
        Ok(())
    }

    fn drop_tab(&mut self, id: String, target: String) -> Result<(), String> {
        let source = self.index(&id)?;
        let to = self.index(&target)?;
        if source == to || self.tabs[source].pin != self.tabs[to].pin {
            return Err("Choose a different tab with the same pin scope.".into());
        }
        if self.tabs[source].group != self.tabs[to].group {
            let group = self.tabs[to].group.clone();
            self.reduce(Action::Group {
                id: id.clone(),
                group,
            })?;
        }
        let from = self.index(&id)?;
        let to = self.index(&target)?;
        let row = self.tabs.remove(from);
        self.tabs.insert(to, row);
        Ok(())
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        self.tabs
            .iter()
            .position(|tab| tab.pages.iter().any(|p| p == id))
            .ok_or_else(|| "Unknown page".into())
    }

    fn selected_index(&self) -> Result<usize, String> {
        self.index(self.active().ok_or("No selected page")?)
    }

    fn pin_count(&self) -> usize {
        self.tabs
            .iter()
            .take_while(|tab| tab.pin != Pin::None)
            .count()
    }

    fn reduce(&mut self, action: Action) -> Result<(), String> {
        match action {
            Action::RenameGroup { group, replacement } => self.rename_group(group, replacement)?,
            Action::DropTab { id, target } => self.drop_tab(id, target)?,
            Action::Open { id } => {
                self.selected = Some(id.clone());
                self.tabs.push(Tab::new(id));
            }
            Action::Select { id } => {
                let index = self.index(&id)?;
                self.tabs[index].active = id.clone();
                self.selected = Some(id);
            }
            Action::SelectIndex { index } => {
                self.selected = Some(
                    self.tabs
                        .get(index)
                        .ok_or("Unknown tab index")?
                        .active
                        .clone(),
                );
            }
            Action::Cycle { delta } => {
                if !self.tabs.is_empty() {
                    let next = (self.selected_index()? as i64 + i64::from(delta))
                        .rem_euclid(self.tabs.len() as i64) as usize;
                    self.selected = Some(self.tabs[next].active.clone());
                }
            }
            Action::Close { id, whole } => self.close(self.index(&id)?, &id, whole),
            Action::Split { id } => {
                let current = self.selected_index()?;
                let other = self.index(&id)?;
                if current == other
                    || [current, other]
                        .iter()
                        .any(|&i| self.tabs[i].split() || self.tabs[i].pin != Pin::None)
                {
                    return Err("Choose two unpinned pages in this workspace.".into());
                }
                self.tabs[current].pages.push(id);
                self.tabs.remove(other);
            }
            Action::Unlink => {
                let index = self.selected_index()?;
                if !self.tabs[index].split() {
                    return Err("No linked panes".into());
                }
                let tab = &mut self.tabs[index];
                let mut right = Tab::new(tab.pages.remove(1));
                tab.active.clone_from(&tab.pages[0]);
                right.group.clone_from(&tab.group);
                self.tabs.insert((index + 1).max(self.pin_count()), right);
            }
            Action::Reorder { id, delta } => self.reorder(self.index(&id)?, delta),
            Action::Group { id, group } => {
                let mut tab = self.tabs.remove(self.index(&id)?);
                tab.group = group.as_deref().and_then(group_name);
                let insert = if let Some(name) = &tab.group {
                    self.folded.remove(name);
                    tab.pin = Pin::None;
                    self.tabs
                        .iter()
                        .rposition(|t| t.group == tab.group)
                        .map_or(self.tabs.len(), |index| index + 1)
                } else if tab.pin != Pin::None {
                    self.pin_count()
                } else {
                    self.tabs.len()
                };
                self.tabs.insert(insert, tab);
            }
            Action::Pin { id, pin } => {
                let mut tab = self.tabs.remove(self.index(&id)?);
                tab.group = None;
                tab.pin = pin;
                let index = if pin == Pin::None {
                    self.tabs.len()
                } else {
                    self.pin_count()
                };
                self.tabs.insert(index, tab);
            }
            Action::Ratio { ratio } => {
                let index = self.selected_index()?;
                if !self.tabs[index].split() {
                    return Err("No divider on a single page".into());
                }
                self.tabs[index].ratio = ratio;
            }
            Action::Fold { group } => {
                if !self
                    .tabs
                    .iter()
                    .any(|tab| tab.group.as_ref() == Some(&group))
                {
                    return Err("Unknown group".into());
                }
                if !self.folded.remove(&group) {
                    self.folded.insert(group);
                }
            }
        }
        Ok(())
    }

    fn close(&mut self, index: usize, id: &str, whole: bool) {
        let selected = self.selected.as_ref() == Some(&self.tabs[index].active);
        if !whole && self.tabs[index].split() {
            let tab = &mut self.tabs[index];
            tab.pages.retain(|p| p != id);
            tab.active.clone_from(&tab.pages[0]);
        } else {
            self.tabs.remove(index);
        }
        if selected {
            self.selected = self
                .tabs
                .get(index)
                .or_else(|| self.tabs.last())
                .map(|t| t.active.clone());
        }
    }

    fn block(&self, index: usize) -> Range<usize> {
        let group = &self.tabs[index].group;
        let mut range = index..index + 1;
        if group.is_some() {
            while range.start > 0 && self.tabs[range.start - 1].group == *group {
                range.start -= 1;
            }
            while range.end < self.tabs.len() && self.tabs[range.end].group == *group {
                range.end += 1;
            }
        }
        range
    }

    fn reorder(&mut self, index: usize, delta: i32) {
        let Some(next) = index
            .checked_add_signed(delta as isize)
            .filter(|&i| i < self.tabs.len())
        else {
            return;
        };
        let (tab, other) = (&self.tabs[index], &self.tabs[next]);
        if (tab.pin == Pin::None) != (other.pin == Pin::None) {
            return;
        }
        if tab.group == other.group {
            self.tabs.swap(index, next);
        } else {
            let (source, target) = (self.block(index), self.block(next));
            if delta < 0 {
                self.tabs[target.start..source.end].rotate_right(source.len());
            } else {
                self.tabs[source.start..target.end].rotate_left(source.len());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
    pub space: Workspace,
}

impl Project {
    pub fn new(name: String) -> Self {
        Self {
            name,
            space: Workspace::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Desktop {
    pub projects: Vec<Project>,
    pub active: usize,
    pub provider: Option<String>,
    pub show_history: bool,
    pub compact_titles: bool,
    pub separate_addresses: bool,
    pub minimum_tab_width: i32,
    #[serde(default)]
    pub strip: bool,
}

impl Desktop {
    pub fn reconcile<'a>(
        &mut self,
        pages: impl IntoIterator<Item = (&'a str, bool)>,
        selected: Option<&str>,
    ) -> Result<(), String> {
        if self.active >= self.projects.len()
            || !matches!(self.minimum_tab_width, 120 | 140 | 160)
            || self
                .provider
                .as_deref()
                .is_some_and(|p| !crate::PROVIDERS.contains(&p))
        {
            return Err("Invalid workspace settings".into());
        }
        let valid: std::collections::BTreeMap<_, _> = pages.into_iter().collect();
        let mut found = BTreeSet::new();
        for (index, project) in self.projects.iter_mut().enumerate() {
            if project.name.trim().is_empty() || project.name.contains('\0') {
                return Err("Invalid workspace name".into());
            }
            let space = &mut project.space;
            space.validate()?;
            space.tabs.retain_mut(|tab| {
                tab.pages.retain(|id| valid.contains_key(id.as_str()));
                if tab.pages.is_empty() {
                    return false;
                }
                if !tab.pages.contains(&tab.active) {
                    tab.active.clone_from(&tab.pages[0]);
                }
                true
            });
            for tab in &space.tabs {
                for id in &tab.pages {
                    if !found.insert(id.clone()) || valid[id.as_str()] != (tab.pin != Pin::None) {
                        return Err("Inconsistent workspace page".into());
                    }
                }
            }
            space.folded.retain(|name| {
                space
                    .tabs
                    .iter()
                    .any(|tab| tab.group.as_ref() == Some(name))
            });
            if space.current().is_none() {
                space.selected = space.tabs.first().map(|t| t.active.clone());
            }
            if let Some(id) = selected {
                if let Ok(tab) = space.index(id) {
                    self.active = index;
                    space.tabs[tab].active = id.to_owned();
                    space.selected = Some(id.to_owned());
                }
            }
            space.validate()?;
        }
        if found.len() != valid.len() || selected.is_some_and(|id| !found.contains(id)) {
            return Err("Missing workspace page".into());
        }
        Ok(())
    }
}
