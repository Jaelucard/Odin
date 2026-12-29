mod actions;
mod panels;
mod workflow;

use crate::cli::{web_address, Options};
use crate::library::{identifier, Library};
use crate::managed::{Event, Managed, SessionTab};
use crate::product_ui::{Command, Item, MenuAnchor, MenuItem, Model, Panel, Placeholder, RowItem};
use crate::window::Window;
use odin_shell::{title, Action, Pin, Workspace};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) trait SessionEngine {
    fn ids(&self) -> Vec<String>;
    fn ready(&self, id: &str) -> bool;
    fn url(&self, id: &str) -> Option<&str>;
    fn generation(&self, id: &str) -> Option<u64>;
    fn verified(&self, id: &str) -> bool;
    fn edited(&self, id: &str) -> bool;
    fn keep(&self, id: &str) -> Option<&str>;
    fn checkpoint(&mut self, ordered: &[SessionTab], selected: Option<&str>) -> Result<(), String>;
    fn checkpoint_reopen(
        &mut self,
        ordered: &[SessionTab],
        selected: Option<&str>,
        id: &str,
        generation: u64,
        url: &str,
    ) -> Result<(), String>;
}

impl SessionEngine for Managed {
    fn ids(&self) -> Vec<String> {
        Managed::ids(self)
    }
    fn ready(&self, id: &str) -> bool {
        Managed::ready(self, id)
    }
    fn url(&self, id: &str) -> Option<&str> {
        Managed::url(self, id)
    }
    fn generation(&self, id: &str) -> Option<u64> {
        Managed::generation(self, id)
    }
    fn verified(&self, id: &str) -> bool {
        Managed::verified(self, id)
    }
    fn edited(&self, id: &str) -> bool {
        Managed::edited(self, id)
    }
    fn keep(&self, id: &str) -> Option<&str> {
        Managed::keep(self, id)
    }
    fn checkpoint(&mut self, ordered: &[SessionTab], selected: Option<&str>) -> Result<(), String> {
        Managed::checkpoint(self, ordered, selected)
    }
    fn checkpoint_reopen(
        &mut self,
        ordered: &[SessionTab],
        selected: Option<&str>,
        id: &str,
        generation: u64,
        url: &str,
    ) -> Result<(), String> {
        Managed::checkpoint_reopen(self, ordered, selected, id, generation, url)
    }
}

const CHECKPOINT_DEBOUNCE: Duration = Duration::from_millis(600);
const CHECKPOINT_RETRY_BASE: Duration = Duration::from_millis(500);
const CHECKPOINT_RETRY_CAP: Duration = Duration::from_secs(8);

#[derive(Default)]
struct CheckpointSchedule {
    pending: Option<Instant>,
    due: Option<Instant>,
    failures: u32,
}

impl CheckpointSchedule {
    fn mark(&mut self, now: Instant) {
        self.pending.get_or_insert(now);
        if self.due.is_none() {
            self.due = Some(now + CHECKPOINT_DEBOUNCE);
        }
    }

    fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn is_due(&self, now: Instant) -> bool {
        self.pending.is_some() && self.due.is_some_and(|at| now >= at)
    }

    fn on_success(&mut self) {
        self.pending = None;
        self.due = None;
        self.failures = 0;
    }

    fn on_failure(&mut self, now: Instant) -> Duration {
        self.pending.get_or_insert(now);
        let shift = self.failures.min(4);
        let delay = CHECKPOINT_RETRY_BASE
            .saturating_mul(1u32 << shift)
            .min(CHECKPOINT_RETRY_CAP);
        self.failures = self.failures.saturating_add(1);
        self.due = Some(now + delay);
        delay
    }
}

fn confirm_session_file(path: &Path, id: &str, generation: u64, url: &str) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let snapshot: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    let found = snapshot["session"]["pages"]
        .as_array()
        .is_some_and(|pages| {
            pages.iter().any(|page| {
                let record = &page["record"];
                record["key"]["profile"].as_str() == Some("test")
                    && record["key"]["tab"].as_str() == Some(id)
                    && record["generation"].as_u64() == Some(generation)
                    && record["url"].as_str() == Some(url)
            })
        });
    if found {
        Ok(())
    } else {
        Err("Reopened page was not confirmed in the saved session.".into())
    }
}

struct Project {
    name: String,
    space: Workspace,
}

impl Project {
    fn new(name: String) -> Self {
        Self {
            name,
            space: Workspace::default(),
        }
    }
}

enum Focus {
    Address(Option<String>),
    Page,
    Panel,
}

struct Attempt {
    entry: String,
    generation: u64,
    failure: Option<String>,
    checkpoint_pending_url: Option<String>,
}

#[derive(Clone)]
enum Edit {
    Add(bool),
    Name,
    Group(String),
    RenameGroup(String),
    Organize(String),
    RenameProject,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum StripTarget {
    Tab(String),
    FoldedGroup(String),
}

#[derive(Clone)]
enum Row {
    Page(String),
    Project(usize),
    Link(String),
    Visit(String),
    Search(String),
    Command(Command),
    SetKeep(&'static str),
    Setting(usize),
    Submit,
}

struct PanelState {
    kind: Panel,
    query: String,
    selected: usize,
    entries: Vec<(String, Row)>,
    edit: Option<Edit>,
}

pub struct Product {
    projects: Vec<Project>,
    active: usize,
    bench: bool,
    workflow: Option<String>,
    library: Option<Library>,
    attempts: HashMap<String, Attempt>,
    visits: Vec<(u64, String, String)>,
    next_visit: u64,
    touched: HashMap<String, Instant>,
    exclude: HashSet<String>,
    dismissed: HashMap<String, Instant>,
    panel: Option<PanelState>,
    pinned: bool,
    notice: String,
    focus: Option<Focus>,
    checkpoints: CheckpointSchedule,
    session_file: Option<PathBuf>,
    checkpoint_notice: Option<String>,
    checkpointing: bool,
    dirty: bool,
    compact_titles: bool,
    separate_addresses: bool,
    minimum_tab_width: i32,
    provider: Option<&'static str>,
    show_history: bool,
    return_panel: Option<Panel>,
}

impl Product {
    pub fn start(
        options: &Options,
        root: &Path,
        tasks: &[Value],
        engine: &mut Managed,
    ) -> Result<Self, String> {
        let mut state = Self {
            projects: vec![Project::new("Workspace".into())],
            active: 0,
            bench: options.bench,
            workflow: options.workflow.clone(),
            library: None,
            attempts: HashMap::new(),
            visits: vec![],
            next_visit: 0,
            touched: HashMap::new(),
            exclude: HashSet::new(),
            dismissed: HashMap::new(),
            panel: None,
            pinned: false,
            notice: String::new(),
            focus: None,
            checkpoints: CheckpointSchedule::default(),
            session_file: (!options.bench)
                .then(|| root.join("recovery").join("odin-74657374.json")),
            checkpoint_notice: None,
            checkpointing: false,
            dirty: true,
            compact_titles: false,
            separate_addresses: false,
            minimum_tab_width: 120,
            provider: None,
            show_history: true,
            return_panel: None,
        };
        if !options.bench {
            match Library::open(root, options.workflow.as_deref()) {
                Ok(library) => state.library = Some(library),
                Err(message) => state.notice = message,
            }
            let plan = engine.resume(
                options.workflow.as_deref(),
                tasks,
                options.workflow.is_some() && !options.unclassified,
            )?;
            for page in plan.pages {
                let id = page.id;
                state.space_mut().apply(Action::Open { id: id.clone() })?;
                if page.pinned {
                    state.space_mut().apply(Action::Pin {
                        id,
                        pin: Pin::Project,
                    })?;
                }
            }
            if let Some(id) = plan.selected {
                state.space_mut().apply(Action::Select { id })?;
                state.focus = Some(Focus::Page);
            } else {
                state.dashboard(None)?;
            }
        }
        Ok(state)
    }

    fn space(&self) -> &Workspace {
        &self.projects[self.active].space
    }
    fn space_mut(&mut self) -> &mut Workspace {
        &mut self.projects[self.active].space
    }

    pub fn current(&self) -> Option<&str> {
        self.space().active()
    }

    fn id(&self) -> Result<String, String> {
        self.current()
            .map(str::to_owned)
            .ok_or("No selected tab".into())
    }

    fn locate(&self, id: &str) -> Option<usize> {
        self.projects.iter().position(|project| {
            project
                .space
                .tabs
                .iter()
                .any(|tab| tab.pages.iter().any(|key| key == id))
        })
    }

    fn changed(&mut self) {
        self.dirty = true;
        if !self.bench {
            self.checkpoints.mark(Instant::now());
        }
    }

    pub fn inform_checkpoint_error(&mut self, error: &str) {
        let message = format!("Session changes could not be confirmed. {error}");
        self.checkpoint_notice = Some(message.clone());
        self.inform(message);
    }

    fn clear_checkpoint_notice(&mut self) {
        if let Some(previous) = self.checkpoint_notice.take() {
            if self.notice == previous {
                self.notice.clear();
                self.dirty = true;
            }
        }
    }

    fn focus_current(&mut self) {
        self.focus = Some(Focus::Page);
        if let Some(id) = self.current().map(str::to_owned) {
            self.touched.insert(id, Instant::now());
        }
        self.changed();
    }

    pub fn inform(&mut self, text: impl Into<String>) {
        self.notice = text.into();
        self.dirty = true;
    }

    fn dashboard(&mut self, prefill: Option<String>) -> Result<String, String> {
        let id = identifier()?;
        self.space_mut().apply(Action::Open { id: id.clone() })?;
        self.close_panel(false);
        self.focus = Some(Focus::Address(prefill));
        self.changed();
        Ok(id)
    }

    pub fn open(
        &mut self,
        engine: &mut Managed,
        id: &str,
        url: &str,
        task: Option<&Value>,
    ) -> Result<(), String> {
        if self.locate(id).is_some() {
            return Err("Page already open".into());
        }
        let mut next = self.space().clone();
        next.apply(Action::Open { id: id.into() })?;
        engine.open(id, url, task)?;
        *self.space_mut() = next;
        self.close_panel(false);
        self.focus_current();
        Ok(())
    }

    pub(super) fn select_page(&mut self, id: &str) -> Result<(), String> {
        let project = self.locate(id).ok_or("Unknown tab")?;
        self.projects[project]
            .space
            .apply(Action::Select { id: id.to_owned() })?;
        self.active = project;
        self.close_panel(false);
        self.focus_current();
        Ok(())
    }

    pub(super) fn expand_and_select_group(&mut self, group: &str) -> Result<(), String> {
        let chosen = self
            .space()
            .current()
            .filter(|tab| tab.group.as_deref() == Some(group))
            .or_else(|| {
                self.space()
                    .tabs
                    .iter()
                    .find(|tab| tab.group.as_deref() == Some(group))
            })
            .map(|tab| tab.active.clone())
            .ok_or("Unknown group")?;
        self.space_mut().apply(Action::Fold {
            group: group.to_owned(),
        })?;
        self.select_page(&chosen)
    }

    pub(super) fn select_strip_tab(&mut self, id: &str) -> Result<(), String> {
        if let Some(group) = self
            .space()
            .tabs
            .iter()
            .find(|tab| tab.pages.iter().any(|page| page == id))
            .and_then(|tab| tab.group.as_ref())
            .filter(|group| self.space().folded.contains(group.as_str()))
            .cloned()
        {
            return self.expand_and_select_group(&group);
        }
        self.select_page(id)
    }

    pub(super) fn strip_targets(&self) -> Vec<StripTarget> {
        let mut targets = Vec::new();
        for (index, project) in self.projects.iter().enumerate() {
            if index != self.active {
                for tab in project.space.tabs.iter().filter(|t| t.pin == Pin::Profile) {
                    targets.push(StripTarget::Tab(tab.active.clone()));
                }
            }
        }
        let mut seen_folded = HashSet::new();
        for tab in &self.space().tabs {
            if let Some(group) = tab.group.as_ref() {
                if self.space().folded.contains(group) {
                    if seen_folded.insert(group.as_str()) {
                        targets.push(StripTarget::FoldedGroup(group.clone()));
                    }
                    continue;
                }
            }
            targets.push(StripTarget::Tab(tab.active.clone()));
        }
        targets
    }

    pub fn select(&mut self, engine: &Managed, id: &str) -> Result<bool, String> {
        let unloaded = engine.load(id) == Some("unloaded");
        self.select_page(id)?;
        Ok(unloaded)
    }

    pub fn close(&mut self, engine: &mut Managed, id: &str) -> Result<(), String> {
        let index = self.locate(id).ok_or("Unknown tab")?;
        let mut next = self.projects[index].space.clone();
        let peer = next
            .tabs
            .iter()
            .find(|t| t.pages.iter().any(|page| page == id))
            .and_then(|t| t.pages.iter().find(|page| page.as_str() != id))
            .cloned();
        next.apply(Action::Close {
            id: id.to_owned(),
            whole: false,
        })?;
        if engine.generation(id).is_some() {
            engine.close(id)?;
        }
        self.projects[index].space = next;
        self.attempts.remove(id);
        self.touched.remove(id);
        self.exclude.remove(id);
        self.dismissed.remove(id);
        if let Some(other) = peer {
            engine.set_split(&other, false)?;
        }
        if self.current().is_none() && !self.bench {
            self.dashboard(None)?;
        } else {
            self.focus_current();
        }
        Ok(())
    }

    fn session_tabs<E: SessionEngine>(&self, engine: &E) -> Vec<SessionTab> {
        let mut pages = Vec::new();
        for project in &self.projects {
            for tab in &project.space.tabs {
                for id in &tab.pages {
                    if let Some(keep) = engine.keep(id) {
                        pages.push(SessionTab {
                            id: id.clone(),
                            keep: keep.into(),
                            pinned: tab.pin != Pin::None,
                        });
                    }
                }
            }
        }
        pages
    }

    pub fn checkpoint(&mut self, engine: &mut Managed) -> Result<(), String> {
        self.checkpoint_at(engine, Instant::now())
    }

    pub(super) fn checkpoint_at<E: SessionEngine>(
        &mut self,
        engine: &mut E,
        now: Instant,
    ) -> Result<(), String> {
        if self.bench {
            return Ok(());
        }
        if self.checkpointing {
            return Err("Session checkpoint already in progress".into());
        }
        self.checkpointing = true;
        let pages = self.session_tabs(engine);
        let result = engine.checkpoint(&pages, self.current());
        self.checkpointing = false;
        match result {
            Ok(()) => {
                self.checkpoints.on_success();
                self.clear_checkpoint_notice();
                self.reconcile_recovered_attempts(engine, &pages, None);
                Ok(())
            }
            Err(error) => {
                self.checkpoints.on_failure(now);
                Err(error)
            }
        }
    }

    pub(super) fn commit_reopen_session<E: SessionEngine>(
        &mut self,
        engine: &mut E,
        id: &str,
        generation: u64,
        url: &str,
        now: Instant,
    ) -> Result<(), String> {
        if self.bench {
            return Err("Session persistence is disabled".into());
        }
        if self.checkpointing {
            return Err("Session checkpoint already in progress".into());
        }
        self.checkpointing = true;
        let pages = self.session_tabs(engine);
        let result = engine
            .checkpoint_reopen(&pages, self.current(), id, generation, url)
            .and_then(|()| {
                if let Some(path) = self.session_file.as_deref() {
                    confirm_session_file(path, id, generation, url)?;
                }
                Ok(())
            });
        self.checkpointing = false;
        match result {
            Ok(()) => {
                self.checkpoints.on_success();
                self.clear_checkpoint_notice();
                self.reconcile_recovered_attempts(engine, &pages, Some(id));
                Ok(())
            }
            Err(error) => {
                self.checkpoints.on_failure(now);
                Err(error)
            }
        }
    }

    fn reconcile_recovered_attempts<E: SessionEngine>(
        &mut self,
        engine: &E,
        pages: &[SessionTab],
        skip: Option<&str>,
    ) {
        let recovered: Vec<String> = self
            .attempts
            .iter()
            .filter_map(|(id, attempt)| {
                if skip == Some(id.as_str()) {
                    return None;
                }
                let url = attempt.checkpoint_pending_url.as_deref()?;
                let included = pages.iter().any(|page| page.id == *id);
                let unchanged = included
                    && engine.ready(id)
                    && engine.verified(id)
                    && !engine.edited(id)
                    && engine.generation(id) == Some(attempt.generation)
                    && engine.url(id) == Some(url);
                let confirmed = unchanged
                    && self.session_file.as_deref().is_none_or(|path| {
                        confirm_session_file(path, id, attempt.generation, url).is_ok()
                    });
                confirmed.then(|| id.clone())
            })
            .collect();
        if recovered.is_empty() {
            return;
        }
        let mut retained = false;
        for id in recovered {
            if let Some(attempt) = self.attempts.remove(&id) {
                if self
                    .library
                    .as_ref()
                    .is_some_and(|lib| lib.get(&attempt.entry).is_ok())
                {
                    retained = true;
                }
            }
        }
        if retained {
            self.inform("Session saved. The saved link was retained in Visit Later.");
        } else {
            self.dirty = true;
        }
    }

    pub fn flush_pending_checkpoint(&mut self, engine: &mut Managed) {
        self.flush_pending_checkpoint_at(engine, Instant::now());
    }

    pub(super) fn flush_pending_checkpoint_at<E: SessionEngine>(
        &mut self,
        engine: &mut E,
        now: Instant,
    ) {
        if self.bench || self.checkpointing || !self.checkpoints.is_pending() {
            return;
        }
        if let Err(error) = self.checkpoint_at(engine, now) {
            self.inform_checkpoint_error(&error);
        }
    }

    pub(super) fn flush_due_checkpoint<E: SessionEngine>(&mut self, engine: &mut E, now: Instant) {
        if self.checkpoints.is_due(now) {
            if let Err(error) = self.checkpoint_at(engine, now) {
                self.inform_checkpoint_error(&error);
            }
        }
    }

    fn label(&self, engine: &Managed, id: &str) -> String {
        let title = engine
            .title(id)
            .filter(|s| !s.is_empty())
            .or_else(|| engine.url(id))
            .unwrap_or("New tab");
        if self.compact_titles {
            if let Some(host) = engine
                .url(id)
                .and_then(|s| url::Url::parse(s).ok())
                .and_then(|u| u.host_str().map(str::to_string))
            {
                return host;
            }
        }
        title.chars().take(160).collect()
    }

    fn item(&self, engine: &Managed, id: &str, pinned: bool) -> Item {
        Item {
            id: id.to_owned(),
            title: self.label(engine, id),
            active: self.current() == Some(id),
            pinned,
        }
    }

    fn tabs(&self, engine: &Managed) -> Vec<Item> {
        let mut result = vec![];
        for (index, project) in self.projects.iter().enumerate() {
            if index != self.active {
                for tab in project.space.tabs.iter().filter(|t| t.pin == Pin::Profile) {
                    result.push(self.item(engine, &tab.active, true));
                }
            }
        }
        let mut last = None;
        for tab in &self.space().tabs {
            let mut item = self.item(engine, &tab.active, tab.pin != Pin::None);
            if let Some(other) = tab.pages.iter().find(|p| **p != tab.active) {
                item.title = title(&item.title, Some(&self.label(engine, other)));
            }
            if let Some(group) = tab.group.as_ref() {
                if self.space().folded.contains(group) && !item.active {
                    if last == Some(group)
                        || self.space().current().and_then(|t| t.group.as_ref()) == Some(group)
                    {
                        continue;
                    }
                    item.title = format!(
                        "{}  ({})",
                        group,
                        self.space()
                            .tabs
                            .iter()
                            .filter(|t| t.group.as_ref() == Some(group))
                            .count()
                    );
                } else if !tab.split() {
                    item.title = format!("{group} / {}", item.title);
                }
            }
            last = tab.group.as_ref();
            result.push(item);
        }
        result
    }

    fn placeholder(&self, engine: &Managed, id: &str) -> Option<Placeholder> {
        if engine.generation(id).is_none() {
            return Some(Placeholder {
                title: "New tab".into(),
                detail: "Enter a web address or search. Choose a provider on your first search."
                    .into(),
                primary: "Visit Later".into(),
                secondary: "Commands".into(),
            });
        }
        if engine.review_address(id) {
            return Some(Placeholder{title:"Review this address".into(),detail:"Odin kept the address. The original request and any form text cannot be restored.".into(),primary:"Review address".into(),secondary:"Close tab".into()});
        }
        engine.failure(id).map(|detail| {
            let primary = if engine.has_saved_restore(id)
                || self.attempts.contains_key(id)
                || engine.can_retry_ordinary(id)
            {
                "Retry"
            } else if engine.edited(id) {
                ""
            } else {
                "Review address"
            };
            Placeholder {
                title: "Could not load this page".into(),
                detail: detail.into(),
                primary: primary.into(),
                secondary: "Close tab".into(),
            }
        })
    }

    fn model(&mut self, engine: &Managed) -> Model {
        let panel = self.section(engine);
        let current = self.current();
        let url = current.and_then(|id| engine.url(id)).unwrap_or_default();
        let tab = self.space().current();
        let is_split = tab.is_some_and(|t| t.split());
        let panes = tab
            .map(|tab| {
                tab.pages
                    .iter()
                    .filter(|id| engine.generation(id).is_some())
                    .map(|id| {
                        let mut pane = self.item(engine, id, false);
                        if tab.split() && engine.failure(id).is_some() {
                            pane.title = "Failed to load".into();
                        } else if self.separate_addresses && tab.split() {
                            if let Some(address) = engine.url(id) {
                                pane.title = address.into();
                            }
                        }
                        pane
                    })
                    .collect()
            })
            .unwrap_or_default();
        let placeholder = current
            .filter(|_| !is_split)
            .and_then(|id| self.placeholder(engine, id));
        let bookmarked = self
            .library
            .as_ref()
            .is_some_and(|lib| lib.records().iter().any(|r| r.url == url && r.bookmark));
        let message = current
            .and_then(|id| self.attempts.get(id))
            .and_then(|a| a.failure.as_deref());
        let split_failure = current.filter(|_| is_split).and_then(|id| {
            engine.failure(id).map(|detail| {
                split_failure_status(
                    detail,
                    engine.review_address(id),
                    engine.edited(id),
                    engine.has_saved_restore(id)
                        || self.attempts.contains_key(id)
                        || engine.can_retry_ordinary(id),
                )
            })
        });
        let has_notice = !self.notice.is_empty();
        let (status, split_retry) = if has_notice {
            (self.notice.clone(), false)
        } else if let Some((text, retryable)) = split_failure {
            (text, retryable)
        } else if let Some(text) = message {
            (text.to_owned(), false)
        } else {
            (
                match current.and_then(|id| engine.keep(id)) {
                    Some("keep_loaded") => "Keep loaded",
                    Some("keep_running") => "Keep running",
                    _ => "",
                }
                .into(),
                false,
            )
        };
        Model {
            project: self.projects[self.active].name.clone(),
            tabs: self.tabs(engine),
            minimum_tab_width: self.minimum_tab_width,
            url: url.to_owned(),
            bookmarked,
            status,
            has_notice,
            split_retry,
            panel,
            placeholder,
            panes,
            ratio: tab.map_or(0.5, |t| t.ratio),
        }
    }

    pub fn update(
        &mut self,
        window: &mut Window,
        engine: &mut Managed,
        force: bool,
    ) -> Result<(), String> {
        self.flush_due_checkpoint(engine, Instant::now());
        if self.dirty || force {
            if matches!(self.focus, Some(Focus::Page)) {
                window.focus();
            }
            let model = self.model(engine);
            window.update_product(&model, self.current(), engine)?;
            if let Some(focus) = self.focus.take() {
                match focus {
                    Focus::Page => (),
                    Focus::Panel => window.product().focus_panel(),
                    Focus::Address(prefill) => window.product().focus_address(prefill.as_deref()),
                }
            }
            self.dirty = false;
        }
        window.paint_product(engine)?;
        Ok(())
    }

    pub fn observe(&mut self, engine: &mut Managed, event: &Event) {
        if self.bench {
            return;
        }
        match event {
            Event::Completed { id, result, .. } => {
                self.changed();
                if result.is_ok() && engine.ready(id) {
                    let url = engine.url(id).unwrap_or_default();
                    if self.show_history && web_address(url).is_ok() && url != "about:blank" {
                        self.next_visit += 1;
                        self.visits
                            .push((self.next_visit, self.label(engine, id), url.into()));
                        if self.visits.len() > 500 {
                            self.visits.remove(0);
                        }
                    }
                    if let Err(error) = self.finish_reopen(engine, id) {
                        self.inform(error);
                    }
                }
            }
            Event::Updated { .. } => self.changed(),
            _ => (),
        }
    }
}

pub fn shortcut(mods: u32, key: u16) -> Option<Command> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    Some(match (mods, key) {
        (2, VK_L) => Command::FocusAddress,
        (2, VK_T) => Command::New,
        (2, VK_W) => Command::Close,
        (2, VK_R) | (0, VK_F5) => Command::Reload,
        (2, VK_D) => Command::Bookmark,
        (3, VK_D) => Command::Save,
        (3, VK_S) => Command::Split,
        (3, VK_O) => Command::Overview,
        (3, VK_P) => Command::Palette,
        (3, VK_G) => Command::Group,
        (6, VK_P) => Command::Pane,
        (6, VK_S) => Command::Library,
        (2, VK_H) => Command::History,
        (6, VK_B) => Command::Panel(Panel::Bookmarks),
        (6, VK_I) => Command::Info,
        (6, VK_R) => Command::Panel(Panel::Resources),
        (0, VK_APPS) | (1, VK_F10) => Command::ContextMenu,
        (2, VK_OEM_COMMA) => Command::Settings,
        (4, VK_LEFT) => Command::Back,
        (4, VK_RIGHT) => Command::Forward,
        (6, VK_LEFT) => Command::Divider(-1),
        (6, VK_RIGHT) => Command::Divider(1),
        (6, VK_0) => Command::Divider(0),
        _ => return None,
    })
}

pub(super) fn split_failure_status(
    detail: &str,
    review_address: bool,
    edited: bool,
    retryable: bool,
) -> (String, bool) {
    if review_address {
        (
            format!("Could not load pane ({detail}). Press F5 or click Reload to review address."),
            true,
        )
    } else if edited {
        (
            format!("Could not load pane ({detail}). Retry paused to protect unsaved edits."),
            false,
        )
    } else if retryable {
        (
            format!("Could not load pane ({detail}). Press F5 or click Reload to retry."),
            true,
        )
    } else {
        (
            format!("Could not load pane ({detail}). Press F5 or click Reload to review address."),
            true,
        )
    }
}

#[cfg(test)]
mod durability_tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct FakeEngine {
        id: String,
        url: String,
        generation: u64,
        verified: bool,
        edited: bool,
        fail_checkpoint: bool,
        omit_reopened_record: bool,
        checkpoints: usize,
        library_file: PathBuf,
        session_file: PathBuf,
        saw_link_during_checkpoint: Rc<RefCell<Vec<bool>>>,
    }

    impl FakeEngine {
        fn write_session(&self) {
            let pages = if self.omit_reopened_record {
                json!([])
            } else {
                json!([{
                    "record": {
                        "key": {"profile": "test", "tab": self.id},
                        "generation": self.generation,
                        "url": self.url,
                        "title": "Saved page"
                    },
                    "navigation": "get",
                    "keep": "automatic",
                    "pinned": false
                }])
            };
            let snapshot = json!({
                "version": 1,
                "profile": "test",
                "entries": {},
                "session": {"pages": pages, "selected": {"profile": "test", "tab": self.id}, "rules": {}},
                "generations": {}
            });
            std::fs::create_dir_all(self.session_file.parent().unwrap()).unwrap();
            std::fs::write(&self.session_file, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        }
    }

    impl SessionEngine for FakeEngine {
        fn ids(&self) -> Vec<String> {
            vec![self.id.clone()]
        }
        fn ready(&self, id: &str) -> bool {
            id == self.id
        }
        fn url(&self, id: &str) -> Option<&str> {
            (id == self.id).then_some(self.url.as_str())
        }
        fn generation(&self, id: &str) -> Option<u64> {
            (id == self.id).then_some(self.generation)
        }
        fn verified(&self, id: &str) -> bool {
            id == self.id && self.verified
        }
        fn edited(&self, id: &str) -> bool {
            id == self.id && self.edited
        }
        fn keep(&self, id: &str) -> Option<&str> {
            (id == self.id).then_some("automatic")
        }
        fn checkpoint(
            &mut self,
            _ordered: &[SessionTab],
            _selected: Option<&str>,
        ) -> Result<(), String> {
            self.checkpoints += 1;
            let has_link = std::fs::read_to_string(&self.library_file)
                .map(|s| s.contains(&self.url))
                .unwrap_or(false);
            self.saw_link_during_checkpoint.borrow_mut().push(has_link);
            if self.fail_checkpoint {
                return Err("blocked .next".into());
            }
            self.write_session();
            Ok(())
        }
        fn checkpoint_reopen(
            &mut self,
            ordered: &[SessionTab],
            selected: Option<&str>,
            _id: &str,
            _generation: u64,
            _url: &str,
        ) -> Result<(), String> {
            self.checkpoint(ordered, selected)
        }
    }

    fn setup_reopen_product(dir: &Path, id: &str, url: &str) -> (Product, String, PathBuf) {
        let mut lib = Library::open(dir, Some("http://127.0.0.1:8080")).unwrap();
        let entry = lib
            .add(url, "Saved page", false, Some(("old-tab", 1)))
            .unwrap();
        let mut project = Project::new("Workspace".into());
        project.space.apply(Action::Open { id: id.into() }).unwrap();
        let mut attempts = HashMap::new();
        attempts.insert(
            id.into(),
            Attempt {
                entry: entry.clone(),
                generation: 1,
                failure: None,
                checkpoint_pending_url: None,
            },
        );
        let session_file = dir.join("recovery").join("odin-74657374.json");
        let mut checkpoints = CheckpointSchedule::default();
        checkpoints.mark(Instant::now());
        let product = Product {
            projects: vec![project],
            active: 0,
            bench: false,
            workflow: Some("http://127.0.0.1:8080".into()),
            library: Some(lib),
            attempts,
            visits: vec![],
            next_visit: 0,
            touched: HashMap::new(),
            exclude: HashSet::new(),
            dismissed: HashMap::new(),
            panel: None,
            pinned: false,
            notice: String::new(),
            focus: None,
            checkpoints,
            session_file: Some(session_file.clone()),
            checkpoint_notice: None,
            checkpointing: false,
            dirty: false,
            compact_titles: false,
            separate_addresses: false,
            minimum_tab_width: 120,
            provider: None,
            show_history: true,
            return_panel: None,
        };
        (product, entry, session_file)
    }

    #[test]
    fn reopen_commits_session_before_deleting_saved_link_and_keeps_link_on_disk_failure() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, entry, session_file) =
            setup_reopen_product(dir.path(), "reopened-1", url);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut engine = FakeEngine {
            id: "reopened-1".into(),
            url: url.into(),
            generation: 1,
            verified: true,
            edited: false,
            fail_checkpoint: true,
            omit_reopened_record: false,
            checkpoints: 0,
            library_file: dir.path().join("library-v1.json"),
            session_file: session_file.clone(),
            saw_link_during_checkpoint: seen.clone(),
        };
        product
            .finish_reopen_with(&mut engine, "reopened-1")
            .unwrap();
        assert_eq!(engine.checkpoints, 1);
        assert!(product.library.as_ref().unwrap().get(&entry).is_ok());
        assert!(product
            .attempts
            .get("reopened-1")
            .and_then(|a| a.failure.as_ref())
            .is_some());
        assert!(product.checkpoints.pending.is_some());
        assert!(!product.notice.is_empty());

        let t0 = product.checkpoints.due.unwrap();
        product.flush_due_checkpoint(&mut engine, t0 - Duration::from_millis(1));
        assert_eq!(engine.checkpoints, 1);

        product.flush_due_checkpoint(&mut engine, t0);
        assert_eq!(engine.checkpoints, 2);
        assert!(product.checkpoints.pending.is_some());
        let t1 = product.checkpoints.due.unwrap();
        assert_eq!(t1.duration_since(t0), Duration::from_secs(1));

        engine.fail_checkpoint = false;
        product.flush_due_checkpoint(&mut engine, t1);
        assert_eq!(engine.checkpoints, 3);
        assert!(product.checkpoints.pending.is_none());
        assert!(!product.attempts.contains_key("reopened-1"));
        assert!(product.notice.contains("retained"));
        assert!(confirm_session_file(&session_file, "reopened-1", 1, url).is_ok());
        assert!(product.library.as_ref().unwrap().get(&entry).is_ok());

        let mut retry_engine = FakeRetryEngine::default();
        retry_engine.pages.insert(
            "reopened-1".into(),
            FakePage {
                url: url.into(),
                generation: 1,
                failure: None,
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: false,
            },
        );
        product.primary_with(&mut retry_engine).unwrap();
        assert_eq!(product.space().tabs.len(), 1);
        assert!(retry_engine.opened.is_empty());
        assert!(product
            .retry_entry_with(&mut retry_engine, "reopened-1")
            .is_err());
        assert_eq!(product.space().tabs.len(), 1);
        assert!(retry_engine.opened.is_empty());
        assert!(product.library.as_ref().unwrap().get(&entry).is_ok());
    }

    #[test]
    fn failed_load_and_ambiguous_reopen_retain_fresh_key_retry_after_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, entry, session_file) =
            setup_reopen_product(dir.path(), "ambiguous-1", url);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut engine = FakeEngine {
            id: "ambiguous-1".into(),
            url: url.into(),
            generation: 1,
            verified: false,
            edited: false,
            fail_checkpoint: false,
            omit_reopened_record: false,
            checkpoints: 0,
            library_file: dir.path().join("library-v1.json"),
            session_file,
            saw_link_during_checkpoint: seen,
        };
        product
            .finish_reopen_with(&mut engine, "ambiguous-1")
            .unwrap();
        assert!(product
            .attempts
            .get("ambiguous-1")
            .and_then(|a| a.failure.as_ref())
            .is_some());
        product.checkpoint_at(&mut engine, Instant::now()).unwrap();
        assert!(product.attempts.contains_key("ambiguous-1"));
        assert!(product.library.as_ref().unwrap().get(&entry).is_ok());

        let mut retry_engine = FakeRetryEngine::default();
        retry_engine.pages.insert(
            "ambiguous-1".into(),
            FakePage {
                url: url.into(),
                generation: 1,
                failure: None,
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: false,
            },
        );
        product.primary_with(&mut retry_engine).unwrap();
        assert_eq!(retry_engine.opened.len(), 1);
        let replacement = retry_engine.opened[0].0.clone();
        assert_ne!(replacement, "ambiguous-1");
        assert!(product.attempts.contains_key(&replacement));
        assert!(!product.attempts.contains_key("ambiguous-1"));
        assert!(product.library.as_ref().unwrap().get(&entry).is_ok());

        let fail_dir = tempfile::tempdir().unwrap();
        let (mut fail_product, fail_entry, fail_session) =
            setup_reopen_product(fail_dir.path(), "failed-load-1", url);
        let mut fail_session_engine = FakeEngine {
            id: "failed-load-1".into(),
            url: url.into(),
            generation: 1,
            verified: false,
            edited: false,
            fail_checkpoint: false,
            omit_reopened_record: false,
            checkpoints: 0,
            library_file: fail_dir.path().join("library-v1.json"),
            session_file: fail_session,
            saw_link_during_checkpoint: Rc::new(RefCell::new(Vec::new())),
        };
        fail_product
            .checkpoint_at(&mut fail_session_engine, Instant::now())
            .unwrap();
        assert!(fail_product.attempts.contains_key("failed-load-1"));
        let mut fail_retry_engine = FakeRetryEngine::default();
        fail_retry_engine.pages.insert(
            "failed-load-1".into(),
            FakePage {
                url: url.into(),
                generation: 1,
                failure: Some("HTTP 503".into()),
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: true,
            },
        );
        fail_product.primary_with(&mut fail_retry_engine).unwrap();
        assert_eq!(fail_retry_engine.opened.len(), 1);
        assert_ne!(fail_retry_engine.opened[0].0, "failed-load-1");
        assert!(!fail_product.attempts.contains_key("failed-load-1"));
        assert!(fail_product
            .attempts
            .contains_key(&fail_retry_engine.opened[0].0));
        assert!(fail_product
            .library
            .as_ref()
            .unwrap()
            .get(&fail_entry)
            .is_ok());
    }

    #[test]
    fn flush_pending_checkpoint_runs_before_modals_preserves_retry_and_is_non_reentrant() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, _, session_file) = setup_reopen_product(dir.path(), "tab-1", url);
        product.attempts.clear();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut engine = FakeEngine {
            id: "tab-1".into(),
            url: url.into(),
            generation: 1,
            verified: true,
            edited: false,
            fail_checkpoint: false,
            omit_reopened_record: false,
            checkpoints: 0,
            library_file: dir.path().join("library-v1.json"),
            session_file,
            saw_link_during_checkpoint: seen,
        };
        let now = Instant::now();
        product.checkpoints.on_success();
        product.flush_pending_checkpoint_at(&mut engine, now);
        assert_eq!(engine.checkpoints, 0);

        product.checkpoints.mark(now);
        assert!(!product.checkpoints.is_due(now));
        product.flush_pending_checkpoint_at(&mut engine, now);
        assert_eq!(engine.checkpoints, 1);
        assert!(product.checkpoints.pending.is_none());

        engine.fail_checkpoint = true;
        product.checkpoints.mark(now);
        product.flush_pending_checkpoint_at(&mut engine, now);
        assert_eq!(engine.checkpoints, 2);
        assert!(product.checkpoints.pending.is_some());
        assert_eq!(product.checkpoints.failures, 1);
        let due = product.checkpoints.due.unwrap();
        assert_eq!(due.duration_since(now), Duration::from_millis(500));
        assert!(product.checkpoint_notice.is_some());

        product.checkpointing = true;
        product.flush_pending_checkpoint_at(&mut engine, due);
        assert_eq!(engine.checkpoints, 2);
        assert_eq!(product.checkpoints.failures, 1);
        assert_eq!(product.checkpoints.due, Some(due));
        product.checkpointing = false;

        engine.fail_checkpoint = false;
        product.flush_due_checkpoint(&mut engine, due);
        assert_eq!(engine.checkpoints, 3);
        assert!(product.checkpoints.pending.is_none());
        assert!(product.checkpoint_notice.is_none());
    }

    #[test]
    fn reopen_consumes_saved_link_only_after_session_checkpoint_confirms_reopened_tab() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, entry, session_file) =
            setup_reopen_product(dir.path(), "reopened-2", url);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut engine = FakeEngine {
            id: "reopened-2".into(),
            url: url.into(),
            generation: 1,
            verified: true,
            edited: false,
            fail_checkpoint: false,
            omit_reopened_record: true,
            checkpoints: 0,
            library_file: dir.path().join("library-v1.json"),
            session_file: session_file.clone(),
            saw_link_during_checkpoint: seen.clone(),
        };
        product
            .finish_reopen_with(&mut engine, "reopened-2")
            .unwrap();
        assert_eq!(engine.checkpoints, 1);
        assert!(product.library.as_ref().unwrap().get(&entry).is_ok());
        assert!(product.checkpoints.pending.is_some());

        engine.omit_reopened_record = false;
        product
            .finish_reopen_with(&mut engine, "reopened-2")
            .unwrap();
        assert_eq!(engine.checkpoints, 2);
        assert_eq!(*seen.borrow(), vec![true, true]);
        assert!(confirm_session_file(&session_file, "reopened-2", 1, url).is_ok());
        assert!(product.library.as_ref().unwrap().get(&entry).is_err());
        assert!(product.checkpoints.pending.is_none());
    }

    #[test]
    fn failed_checkpoint_keeps_pending_timestamp_and_uses_bounded_backoff() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, _, session_file) = setup_reopen_product(dir.path(), "tab-1", url);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut engine = FakeEngine {
            id: "tab-1".into(),
            url: url.into(),
            generation: 1,
            verified: true,
            edited: false,
            fail_checkpoint: true,
            omit_reopened_record: false,
            checkpoints: 0,
            library_file: dir.path().join("library-v1.json"),
            session_file,
            saw_link_during_checkpoint: seen,
        };
        let mut now = Instant::now();
        let expected = [
            Duration::from_millis(500),
            Duration::from_secs(1),
            Duration::from_secs(2),
            Duration::from_secs(4),
            Duration::from_secs(8),
            Duration::from_secs(8),
        ];
        for delay in expected {
            assert!(product.checkpoint_at(&mut engine, now).is_err());
            assert!(product.checkpoints.pending.is_some());
            let due = product.checkpoints.due.unwrap();
            assert_eq!(due.duration_since(now), delay);
            product.checkpoints.mark(now + Duration::from_millis(10));
            assert_eq!(product.checkpoints.due.unwrap(), due);
            now = due;
        }
    }

    #[derive(Clone)]
    struct FakePage {
        url: String,
        generation: u64,
        failure: Option<String>,
        edited: bool,
        review_address: bool,
        needs_restore: bool,
        has_saved_restore: bool,
        can_retry_ordinary: bool,
    }

    #[derive(Default)]
    struct FakeRetryEngine {
        pages: HashMap<String, FakePage>,
        restored: Vec<String>,
        retried_in_place: Vec<(String, u64)>,
        opened: Vec<(String, String)>,
    }

    impl actions::RetryEngine for FakeRetryEngine {
        fn ids(&self) -> Vec<String> {
            self.pages.keys().cloned().collect()
        }
        fn ready(&self, id: &str) -> bool {
            self.pages
                .get(id)
                .is_some_and(|p| p.failure.is_none() && !p.needs_restore)
        }
        fn visible(&self, _id: &str) -> bool {
            false
        }
        fn url(&self, id: &str) -> Option<&str> {
            self.pages.get(id).map(|p| p.url.as_str())
        }
        fn title(&self, _id: &str) -> Option<&str> {
            None
        }
        fn keep(&self, id: &str) -> Option<&str> {
            self.pages.contains_key(id).then_some("automatic")
        }
        fn generation(&self, id: &str) -> Option<u64> {
            self.pages.get(id).map(|p| p.generation)
        }
        fn failure(&self, id: &str) -> Option<&str> {
            self.pages.get(id).and_then(|p| p.failure.as_deref())
        }
        fn edited(&self, id: &str) -> bool {
            self.pages.get(id).is_some_and(|p| p.edited)
        }
        fn review_address(&self, id: &str) -> bool {
            self.pages.get(id).is_some_and(|p| p.review_address)
        }
        fn needs_restore(&self, id: &str) -> bool {
            self.pages.get(id).is_some_and(|p| p.needs_restore)
        }
        fn has_saved_restore(&self, id: &str) -> bool {
            self.pages.get(id).is_some_and(|p| p.has_saved_restore)
        }
        fn can_retry_ordinary(&self, id: &str) -> bool {
            self.pages.get(id).is_some_and(|p| p.can_retry_ordinary)
        }
        fn open(&mut self, id: &str, url: &str, _task: Option<&Value>) -> Result<(), String> {
            self.pages.insert(
                id.into(),
                FakePage {
                    url: url.into(),
                    generation: 1,
                    failure: None,
                    edited: false,
                    review_address: false,
                    needs_restore: false,
                    has_saved_restore: false,
                    can_retry_ordinary: false,
                },
            );
            self.opened.push((id.into(), url.into()));
            Ok(())
        }
        fn restore(&mut self, id: &str) -> Result<(), String> {
            let page = self.pages.get_mut(id).ok_or("Unknown tab")?;
            page.generation += 1;
            page.failure = None;
            self.restored.push(id.into());
            Ok(())
        }
        fn retry_ordinary(&mut self, id: &str) -> Result<(), String> {
            let page = self.pages.get_mut(id).ok_or("Unknown tab")?;
            if page.edited || !page.can_retry_ordinary {
                return Err("Refused unsafe retry".into());
            }
            page.generation += 1;
            page.failure = None;
            self.retried_in_place.push((id.into(), page.generation));
            Ok(())
        }
        fn load(&self, id: &str) -> Option<&str> {
            let page = self.pages.get(id)?;
            if page.failure.is_some() {
                Some("failed")
            } else if page.needs_restore {
                Some("unloaded")
            } else {
                Some("ready")
            }
        }
    }

    #[test]
    fn primary_retries_ordinary_safe_failures_in_place_and_protects_edits_post_and_saved_paths() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, _, _) = setup_reopen_product(dir.path(), "t19", url);
        product.attempts.clear();
        let mut engine = FakeRetryEngine::default();
        engine.pages.insert(
            "t19".into(),
            FakePage {
                url: url.into(),
                generation: 1,
                failure: Some("HTTP 503".into()),
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: true,
            },
        );
        product.primary_with(&mut engine).unwrap();
        assert_eq!(product.space().tabs.len(), 1);
        assert_eq!(product.current(), Some("t19"));
        assert_eq!(engine.retried_in_place, vec![("t19".into(), 2)]);
        assert!(engine.opened.is_empty());

        product
            .space_mut()
            .apply(Action::Open { id: "t04".into() })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Split { id: "t19".into() })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Select { id: "t19".into() })
            .unwrap();
        engine.pages.get_mut("t19").unwrap().failure = Some("HTTP 503".into());
        product.primary_with(&mut engine).unwrap();
        assert_eq!(product.space().tabs.len(), 1);
        assert_eq!(product.space().peer(), Some("t04"));
        assert_eq!(product.current(), Some("t19"));
        assert_eq!(
            engine.retried_in_place,
            vec![("t19".into(), 2), ("t19".into(), 3)]
        );

        engine.pages.get_mut("t19").unwrap().failure = Some("HTTP 503".into());
        engine.pages.get_mut("t19").unwrap().edited = true;
        assert!(product.primary_with(&mut engine).is_err());
        assert_eq!(product.space().tabs.len(), 1);
        assert_eq!(engine.retried_in_place.len(), 2);

        engine.pages.get_mut("t19").unwrap().edited = false;
        engine.pages.get_mut("t19").unwrap().can_retry_ordinary = false;
        product.primary_with(&mut engine).unwrap();
        assert_eq!(engine.retried_in_place.len(), 2);
        assert_eq!(product.space().tabs.len(), 2);
        assert!(matches!(product.focus, Some(Focus::Address(Some(ref u))) if u == url));

        let saved_dir = tempfile::tempdir().unwrap();
        let (mut saved_product, _, _) = setup_reopen_product(saved_dir.path(), "t24", url);
        saved_product.attempts.clear();
        let mut saved_engine = FakeRetryEngine::default();
        saved_engine.pages.insert(
            "t24".into(),
            FakePage {
                url: url.into(),
                generation: 4,
                failure: Some("HTTP 503".into()),
                edited: false,
                review_address: false,
                needs_restore: true,
                has_saved_restore: true,
                can_retry_ordinary: false,
            },
        );
        saved_product.primary_with(&mut saved_engine).unwrap();
        assert_eq!(saved_engine.restored, vec!["t24".to_string()]);
        assert_eq!(saved_product.space().tabs.len(), 1);

        let attempt_dir = tempfile::tempdir().unwrap();
        let (mut attempt_product, entry, _) =
            setup_reopen_product(attempt_dir.path(), "attempt-1", url);
        let mut attempt_engine = FakeRetryEngine::default();
        attempt_engine.pages.insert(
            "attempt-1".into(),
            FakePage {
                url: url.into(),
                generation: 1,
                failure: Some("HTTP 503".into()),
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: true,
            },
        );
        attempt_product.primary_with(&mut attempt_engine).unwrap();
        assert_eq!(attempt_engine.opened.len(), 1);
        let new_id = attempt_engine.opened[0].0.clone();
        assert_ne!(new_id, "attempt-1");
        assert!(!attempt_product.attempts.contains_key("attempt-1"));
        assert_eq!(
            attempt_product
                .attempts
                .get(&new_id)
                .map(|a| a.entry.as_str()),
            Some(entry.as_str())
        );
    }

    #[test]
    fn remove_uses_stable_link_identity_confirms_title_and_url_and_rejects_stale_rows() {
        let dir = tempfile::tempdir().unwrap();
        let url_a = "http://127.0.0.1:8080/page/t01";
        let url_b = "http://127.0.0.1:8080/page/t04";
        let (mut product, id_a, _) = setup_reopen_product(dir.path(), "t01", url_a);
        let id_b = product
            .library_mut()
            .unwrap()
            .add(url_b, "Field equipment", false, None)
            .unwrap();
        product.panel = Some(PanelState {
            kind: Panel::Later,
            query: String::new(),
            selected: 0,
            entries: vec![
                (format!("link:{id_b}"), Row::Link(id_b.clone())),
                (format!("link:{id_a}"), Row::Link(id_a.clone())),
            ],
            edit: None,
        });

        let mut seen = None;
        product
            .remove_with(&format!("link:{id_b}"), |title, url| {
                seen = Some((title.to_owned(), url.to_owned()));
                false
            })
            .unwrap();
        assert_eq!(seen, Some(("Field equipment".into(), url_b.into())));
        assert!(product.library().unwrap().get(&id_b).is_ok());

        product.library_mut().unwrap().remove(&id_a).unwrap();
        let mut prompted = false;
        assert!(product
            .remove_with(&format!("link:{id_a}"), |_, _| {
                prompted = true;
                true
            })
            .is_err());
        assert!(!prompted);
        assert!(product.library().unwrap().get(&id_b).is_ok());

        product
            .remove_with(&format!("link:{id_b}"), |title, url| {
                title == "Field equipment" && url == url_b
            })
            .unwrap();
        assert!(product.library().unwrap().get(&id_b).is_err());
    }

    #[test]
    fn dismiss_keeps_pinned_library_and_split_status_exposes_retry_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let url = "http://127.0.0.1:8080/page/t19";
        let (mut product, _, _) = setup_reopen_product(dir.path(), "t19", url);
        product.pinned = true;
        product.show_panel(Panel::Later);
        product.dismiss();
        assert!(product
            .panel
            .as_ref()
            .is_some_and(|p| p.kind == Panel::Later));

        product.editor(Edit::Add(false), String::new());
        product.dismiss();
        assert!(product
            .panel
            .as_ref()
            .is_some_and(|p| p.kind == Panel::Later));

        product.pinned = false;
        product.dismiss();
        assert!(product.panel.is_none());

        assert_eq!(
            shortcut(
                0,
                windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE
            ),
            None
        );

        let (text, retry) = split_failure_status("HTTP 503", false, false, true);
        assert!(retry);
        assert!(text.contains("HTTP 503"));
        assert!(text.contains("F5") && text.to_lowercase().contains("retry"));

        let (edited_text, edited_retry) = split_failure_status("HTTP 503", false, true, false);
        assert!(!edited_retry);
        assert!(edited_text.contains("HTTP 503"));
        assert!(edited_text.to_lowercase().contains("edits"));
    }

    #[test]
    fn ctrl_number_shortcuts_follow_displayed_order_shared_pins_folded_groups_and_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let (mut product, _, _) =
            setup_reopen_product(dir.path(), "pin-profile", "http://127.0.0.1:8080/page/t01");
        product
            .space_mut()
            .apply(Action::Pin {
                id: "pin-profile".into(),
                pin: Pin::Profile,
            })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Open {
                id: "w0-other".into(),
            })
            .unwrap();

        let mut second = Project::new("Studio".into());
        for id in ["pin-local", "g1", "g2"] {
            second.space.apply(Action::Open { id: id.into() }).unwrap();
        }
        second
            .space
            .apply(Action::Pin {
                id: "pin-local".into(),
                pin: Pin::Project,
            })
            .unwrap();
        for id in ["g1", "g2"] {
            second
                .space
                .apply(Action::Group {
                    id: id.into(),
                    group: Some("Study".into()),
                })
                .unwrap();
        }
        second
            .space
            .apply(Action::Fold {
                group: "Study".into(),
            })
            .unwrap();
        second
            .space
            .apply(Action::Open { id: "dash".into() })
            .unwrap();
        product.projects.push(second);
        product.active = 1;

        assert_eq!(
            product.strip_targets(),
            vec![
                StripTarget::Tab("pin-profile".into()),
                StripTarget::Tab("pin-local".into()),
                StripTarget::FoldedGroup("Study".into()),
                StripTarget::Tab("dash".into()),
            ]
        );

        product.select_index(0).unwrap();
        assert_eq!(product.active, 0);
        assert_eq!(product.current(), Some("pin-profile"));

        product.active = 1;
        product
            .space_mut()
            .apply(Action::Select { id: "dash".into() })
            .unwrap();
        product.notice.clear();

        product.select_index(1).unwrap();
        assert_eq!(product.active, 1);
        assert_eq!(product.current(), Some("pin-local"));

        product.select_index(8).unwrap();
        assert_eq!(product.current(), Some("dash"));

        product.select_index(4).unwrap();
        product.select_index(7).unwrap();
        assert_eq!(product.current(), Some("dash"));
        assert!(product.notice.is_empty());

        product.select_index(2).unwrap();
        assert!(!product.space().folded.contains("Study"));
        assert_eq!(product.current(), Some("g1"));

        product
            .space_mut()
            .apply(Action::Select { id: "g2".into() })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Fold {
                group: "Study".into(),
            })
            .unwrap();
        product.select_index(2).unwrap();
        assert!(!product.space().folded.contains("Study"));
        assert_eq!(product.current(), Some("g2"));

        product.projects = vec![Project::new("Empty".into())];
        product.active = 0;
        product.select_index(0).unwrap();
        product.select_index(8).unwrap();
    }

    #[test]
    fn selecting_collapsed_group_header_expands_group_preserving_member_or_first() {
        let dir = tempfile::tempdir().unwrap();
        let (mut product, _, _) =
            setup_reopen_product(dir.path(), "t01", "http://127.0.0.1:8080/page/t01");
        product
            .space_mut()
            .apply(Action::Open { id: "t04".into() })
            .unwrap();
        for id in ["t01", "t04"] {
            product
                .space_mut()
                .apply(Action::Group {
                    id: id.into(),
                    group: Some("Study".into()),
                })
                .unwrap();
        }
        product
            .space_mut()
            .apply(Action::Fold {
                group: "Study".into(),
            })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Open { id: "dash".into() })
            .unwrap();
        assert!(product.space().folded.contains("Study"));
        assert_eq!(product.current(), Some("dash"));

        product.select_strip_tab("t01").unwrap();
        assert!(!product.space().folded.contains("Study"));
        assert_eq!(product.current(), Some("t01"));
        let order: Vec<&str> = product
            .space()
            .tabs
            .iter()
            .map(|t| t.active.as_str())
            .collect();
        assert_eq!(order, vec!["t01", "t04", "dash"]);

        product
            .space_mut()
            .apply(Action::Select { id: "t04".into() })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Fold {
                group: "Study".into(),
            })
            .unwrap();
        product.select_strip_tab("t04").unwrap();
        assert!(!product.space().folded.contains("Study"));
        assert_eq!(product.current(), Some("t04"));

        product
            .space_mut()
            .apply(Action::DropTab {
                id: "t04".into(),
                target: "t01".into(),
            })
            .unwrap();
        let reordered: Vec<&str> = product
            .space()
            .tabs
            .iter()
            .map(|t| t.active.as_str())
            .collect();
        assert_eq!(reordered, vec!["t04", "t01", "dash"]);
    }

    #[test]
    fn commands_palette_includes_library_history_url_search_and_reuses_safe_pages() {
        let dir = tempfile::tempdir().unwrap();
        let url_t01 = "http://127.0.0.1:8080/page/t01";
        let url_t04 = "http://127.0.0.1:8080/page/t04";
        let url_t22 = "http://127.0.0.1:8080/page/t22";
        let url_t19 = "http://127.0.0.1:8080/page/t19";
        let mut lib = Library::open(dir.path(), None).unwrap();
        let bm_id = lib.add(url_t01, "Atlas Guide", true, None).unwrap();
        lib.edit(&bm_id, |link| {
            link.folder = vec!["Docs".into(), "Maps".into()];
            link.tags = vec!["atlas".into()];
        })
        .unwrap();
        let later_id = lib.add(url_t04, "Field Kit", false, None).unwrap();
        lib.edit(&later_id, |link| {
            link.folder = vec!["Reading".into(), "Workshop".into()];
            link.tags = vec!["rust".into(), "gear".into()];
        })
        .unwrap();

        let (mut product, _, _) = setup_reopen_product(dir.path(), "t01", url_t01);
        product.workflow = None;
        product.attempts.clear();
        product.library = Some(lib);
        product
            .space_mut()
            .apply(Action::Open { id: "t04".into() })
            .unwrap();
        product.visits = vec![
            (1, "Atlas notes".into(), url_t01.into()),
            (2, "Field equipment".into(), url_t04.into()),
            (3, "Atlas notes".into(), url_t01.into()),
            (
                4,
                "External reference".into(),
                "https://example.org/notes".into(),
            ),
        ];

        let mut engine = FakeRetryEngine::default();
        engine.pages.insert(
            "t01".into(),
            FakePage {
                url: url_t01.into(),
                generation: 1,
                failure: None,
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: false,
            },
        );
        engine.pages.insert(
            "t04".into(),
            FakePage {
                url: url_t04.into(),
                generation: 1,
                failure: None,
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: false,
            },
        );

        let query_palette = |product: &mut Product, engine: &FakeRetryEngine, q: &str| {
            product.show_panel(Panel::Palette);
            product.panel.as_mut().unwrap().query = q.into();
            product.section_with(engine).unwrap()
        };

        let settings = query_palette(&mut product, &engine, "Settings");
        assert_eq!(settings.items[0].id, "cmd:Settings");
        assert!(settings
            .items
            .last()
            .is_some_and(|item| item.id == "search:Settings"));

        let resources = query_palette(&mut product, &engine, "Resources");
        assert_eq!(resources.items[0].id, "cmd:Panel(Resources)");

        let search_only = query_palette(&mut product, &engine, "local palette check");
        assert_eq!(search_only.items.len(), 1);
        assert_eq!(search_only.items[0].id, "search:local palette check");
        assert!(search_only.items[0].label.contains("Choose provider"));

        product.provider = Some("DuckDuckGo");
        let with_provider = query_palette(&mut product, &engine, "local palette check");
        assert!(with_provider.items[0].label.contains("DuckDuckGo"));

        let by_folder = query_palette(&mut product, &engine, "workshop");
        assert_eq!(by_folder.items[0].id, format!("link:{later_id}"));
        assert_eq!(by_folder.items.last().unwrap().id, "search:workshop");

        let by_tag = query_palette(&mut product, &engine, "rust");
        assert_eq!(by_tag.items[0].id, format!("link:{later_id}"));

        let by_bm_folder = query_palette(&mut product, &engine, "maps");
        assert_eq!(by_bm_folder.items[0].id, format!("link:{bm_id}"));

        let by_history = query_palette(&mut product, &engine, "example.org/notes");
        assert_eq!(by_history.items[0].id, "visit:4");
        assert_eq!(
            by_history.items.last().unwrap().id,
            "address:https://example.org/notes"
        );

        let deduped = query_palette(&mut product, &engine, "");
        let t01_visits: Vec<_> = deduped
            .items
            .iter()
            .filter(|item| item.id.starts_with("visit:") && item.label.contains(url_t01))
            .collect();
        assert_eq!(t01_visits.len(), 1);
        assert_eq!(t01_visits[0].id, "visit:3");

        for invalid in [
            r"C:\Private\index.html",
            "https://a@localhost",
            "file:///profile",
            "javascript:alert(1)",
        ] {
            let empty = query_palette(&mut product, &engine, invalid);
            assert!(empty.items.is_empty(), "{invalid}");
        }

        product.workflow = Some("http://127.0.0.1:8080".into());
        let workflow_search = query_palette(&mut product, &engine, "local palette check");
        assert!(workflow_search.items.is_empty());
        product.workflow = None;

        assert_eq!(product.current(), Some("t04"));
        product.visit_url_with(&mut engine, url_t01).unwrap();
        assert_eq!(product.current(), Some("t01"));
        assert_eq!(product.space().tabs.len(), 2);
        assert!(engine.opened.is_empty());

        product
            .space_mut()
            .apply(Action::Split { id: "t04".into() })
            .unwrap();
        product
            .space_mut()
            .apply(Action::Select { id: "t04".into() })
            .unwrap();
        product.visit_url_with(&mut engine, url_t01).unwrap();
        assert_eq!(product.current(), Some("t01"));
        assert_eq!(product.space().peer(), Some("t04"));
        assert!(engine.opened.is_empty());

        let mut other_ws = Project::new("Other".into());
        other_ws
            .space
            .apply(Action::Open { id: "dash".into() })
            .unwrap();
        product.projects.push(other_ws);
        product.active = 1;
        product.visit_url_with(&mut engine, url_t04).unwrap();
        assert_eq!(product.active, 0);
        assert_eq!(product.current(), Some("t04"));
        assert!(engine.opened.is_empty());

        product
            .space_mut()
            .apply(Action::Open { id: "t22".into() })
            .unwrap();
        engine.pages.insert(
            "t22".into(),
            FakePage {
                url: url_t22.into(),
                generation: 1,
                failure: Some("Review address".into()),
                edited: false,
                review_address: true,
                needs_restore: true,
                has_saved_restore: false,
                can_retry_ordinary: false,
            },
        );
        product.visit_url_with(&mut engine, url_t22).unwrap();
        assert_ne!(product.current(), Some("t22"));
        assert_eq!(engine.opened.len(), 1);
        assert_eq!(engine.opened[0].1, url_t22);

        product
            .space_mut()
            .apply(Action::Open { id: "t19".into() })
            .unwrap();
        engine.pages.insert(
            "t19".into(),
            FakePage {
                url: url_t19.into(),
                generation: 1,
                failure: Some("HTTP 503".into()),
                edited: false,
                review_address: false,
                needs_restore: false,
                has_saved_restore: false,
                can_retry_ordinary: true,
            },
        );
        product.visit_url_with(&mut engine, url_t19).unwrap();
        assert_ne!(product.current(), Some("t19"));
        assert_eq!(engine.opened.len(), 2);
    }

    #[test]
    fn menu_items_preserve_indices_and_show_current_keep_and_pin_checkmarks() {
        let items = panels::menu_items(Some("keep_loaded"), Some(Pin::Profile), false);
        assert_eq!(items.len(), 27);
        assert_eq!(items[7].label, "History\tCtrl+H");
        assert!(!items[8].checked);
        assert!(items[9].checked);
        assert!(!items[10].checked);
        assert!(!items[11].checked);
        assert_eq!(items[12].label, "Share pin across workspaces");
        assert!(items[12].checked);
        assert!(!items[13].checked);
        assert_eq!(items[14].label, "Group this tab…\tCtrl+Shift+G");
        assert_eq!(items[15].label, "Fold or expand group");

        let dashboard = panels::menu_items(None, Some(Pin::None), true);
        assert_eq!(dashboard.len(), 28);
        assert!(!dashboard[8].checked && !dashboard[9].checked && !dashboard[10].checked);
        assert!(dashboard[13].checked);
        assert_eq!(dashboard[27].label, "Close active pane");

        assert_eq!(
            shortcut(0, windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_APPS),
            Some(Command::ContextMenu)
        );
        assert_eq!(
            shortcut(1, windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F10),
            Some(Command::ContextMenu)
        );
    }
}
