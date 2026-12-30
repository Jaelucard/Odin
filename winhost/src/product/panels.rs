use super::*;
use crate::product_ui::Section;

impl Product {
    pub(super) fn close_panel(&mut self, force: bool) {
        if force
            || !self.pinned
            || self.panel.as_ref().is_some_and(|s| {
                !matches!(
                    s.kind,
                    Panel::Later | Panel::Bookmarks | Panel::History | Panel::Cleanup
                )
            })
        {
            self.panel = None;
            self.return_panel = None;
        }
        self.dirty = true;
    }

    pub(super) fn show_panel(&mut self, kind: Panel) {
        self.panel = Some(PanelState {
            kind,
            query: String::new(),
            selected: 0,
            entries: Vec::new(),
            edit: None,
        });
        self.focus = Some(Focus::Panel);
        self.dirty = true;
    }

    pub(super) fn editor(&mut self, edit: Edit, query: String) {
        self.return_panel = self.panel.as_ref().map(|p| p.kind);
        self.panel = Some(PanelState {
            kind: Panel::Edit,
            query,
            selected: 0,
            entries: Vec::new(),
            edit: Some(edit),
        });
        self.focus = Some(Focus::Panel);
        self.dirty = true;
    }

    pub(super) fn section(&mut self, engine: &Managed) -> Option<Section> {
        self.section_with(engine)
    }

    pub(super) fn section_with<E: super::actions::RetryEngine>(
        &mut self,
        engine: &E,
    ) -> Option<Section> {
        let panel = self.panel.as_ref()?;
        let kind = panel.kind;
        let raw_query = panel.query.trim();
        let query = raw_query.to_lowercase();
        let mut rows: Vec<(String, String, Row)> = Vec::new();
        let label_for = |id: &str| {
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
            title.chars().take(160).collect::<String>()
        };
        let keep_for = |id: &str| match engine.keep(id) {
            Some("keep_running") => "Keep running",
            Some("keep_loaded") => "Keep loaded",
            _ => "Automatic",
        };
        match kind {
            Panel::Find => rows.push(("find".into(), self.tools.label.clone(), Row::Submit)),
            Panel::Edit => {
                let label = match panel.edit.as_ref()? {
                    Edit::Name => "New workspace name",
                    Edit::RenameProject => "Rename this workspace",
                    Edit::Group(_) => "Group name (leave empty to ungroup)",
                    Edit::RenameGroup(_) => "Rename the group for all of its tabs",
                    Edit::Organize(_) => "Folder/subfolder | tag, tag",
                    Edit::Add(false) => "Save a web address for later",
                    Edit::Add(true) => "Bookmark a web address",
                };
                rows.push(("edit:submit".into(), label.into(), Row::Submit));
            }
            Panel::Later | Panel::Bookmarks => {
                if let Some(lib) = self.library.as_ref() {
                    for link in lib.records().iter().rev().filter(|link| {
                        link.bookmark == (kind == Panel::Bookmarks) && link.matches(&query)
                    }) {
                        rows.push((
                            format!("link:{}", link.id),
                            format_link(link),
                            Row::Link(link.id.clone()),
                        ));
                    }
                }
            }
            Panel::Resources => {
                for id in engine.ids() {
                    let state = if engine.visible(&id) {
                        "Visible"
                    } else {
                        match engine.load(&id) {
                            Some("ready") => "Loaded",
                            Some("failed") => "Failed",
                            Some("unloaded") => "Unloaded",
                            _ => "Loading",
                        }
                    };
                    let keep = keep_for(&id);
                    rows.push((
                        format!("resource:{id}"),
                        format!("{state}   ·   {keep}     {}", label_for(&id)),
                        Row::Page(id),
                    ));
                }
            }
            Panel::History => {
                for (seq, title, url) in self.visits.iter().rev() {
                    rows.push((
                        format!("visit:{seq}"),
                        format!("{title}   {url}"),
                        Row::Visit(url.clone()),
                    ));
                }
            }
            Panel::Overview => {
                for project in &self.projects {
                    for tab in &project.space.tabs {
                        for id in &tab.pages {
                            let label = label_for(id);
                            let details = format!(
                                "{} {} {}",
                                project.name,
                                tab.group.as_deref().unwrap_or(""),
                                engine.url(id).unwrap_or("")
                            );
                            let state = match engine.load(id) {
                                Some("unloaded") => "Sleeping / ",
                                Some("failed") => "Failed / ",
                                _ => "",
                            };
                            rows.push((
                                format!("page:{id}"),
                                format!("{state}{label}    {details}"),
                                Row::Page(id.clone()),
                            ));
                        }
                    }
                }
            }
            Panel::Palette => {
                let matches_text =
                    |text: &str| query.is_empty() || text.to_lowercase().contains(&query);
                for (text, cmd) in [
                    ("New tab   Ctrl+T", Command::New),
                    ("Open Visit Later", Command::Library),
                    ("Save to Visit Later   Ctrl+Shift+D", Command::Save),
                    ("Toggle bookmark   Ctrl+D", Command::Bookmark),
                    ("Bookmarks", Command::Panel(Panel::Bookmarks)),
                    ("Show all tabs   Ctrl+Shift+O", Command::Overview),
                    ("Link or unlink pages   Ctrl+Shift+S", Command::Split),
                    ("Focus other pane   Ctrl+Alt+P", Command::Pane),
                    ("Find in page   Ctrl+F", Command::Find),
                    ("Recent history   Ctrl+H", Command::History),
                    ("Resources   Ctrl+Alt+R", Command::Panel(Panel::Resources)),
                    ("Tab information   Ctrl+Alt+I", Command::Info),
                    ("Suggested cleanup", Command::Panel(Panel::Cleanup)),
                    ("Settings", Command::Settings),
                ] {
                    if matches_text(text) {
                        rows.push((format!("cmd:{cmd:?}"), text.into(), Row::Command(cmd)));
                    }
                }
                for (label, keep) in [
                    ("Automatic", "automatic"),
                    ("Keep loaded", "keep_loaded"),
                    ("Keep running", "keep_running"),
                ] {
                    if matches_text(label) {
                        rows.push((format!("keep:{keep}"), label.into(), Row::SetKeep(keep)));
                    }
                }
                for (index, project) in self.projects.iter().enumerate() {
                    let workspace_label = format!("Workspace / {}", project.name);
                    if matches_text(&workspace_label) {
                        rows.push((
                            format!("project:{index}"),
                            workspace_label,
                            Row::Project(index),
                        ));
                    }
                    for tab in &project.space.tabs {
                        for id in &tab.pages {
                            let label = label_for(id);
                            let details = format!(
                                "{} {} {}",
                                project.name,
                                tab.group.as_deref().unwrap_or(""),
                                engine.url(id).unwrap_or("")
                            );
                            let state = match engine.load(id) {
                                Some("unloaded") => "Sleeping / ",
                                Some("failed") => "Failed / ",
                                _ => "",
                            };
                            let text = format!("{state}{label}    {details}");
                            if matches_text(&text) {
                                rows.push((format!("page:{id}"), text, Row::Page(id.clone())));
                            }
                        }
                    }
                }
                if !self.bench {
                    for (id, title, url) in self.closed.iter().rev() {
                        let text = format!("Recently closed / {title}   {url}");
                        if matches_text(&text) || matches_text("Reopen closed tab   Ctrl+Shift+T") {
                            rows.push((format!("closed:{id}"), text, Row::Closed(id.clone())));
                        }
                    }
                    if let Some(lib) = self.library.as_ref() {
                        for link in lib
                            .records()
                            .iter()
                            .rev()
                            .filter(|link| link.bookmark && link.matches(&query))
                            .take(40)
                        {
                            rows.push((
                                format!("link:{}", link.id),
                                format!("Bookmark / {}", format_link(link)),
                                Row::Link(link.id.clone()),
                            ));
                        }
                        for link in lib
                            .records()
                            .iter()
                            .rev()
                            .filter(|link| !link.bookmark && link.matches(&query))
                            .take(40)
                        {
                            rows.push((
                                format!("link:{}", link.id),
                                format!("Visit Later / {}", format_link(link)),
                                Row::Link(link.id.clone()),
                            ));
                        }
                    }
                    let mut seen_urls = HashSet::new();
                    let mut history_count = 0usize;
                    for (seq, title, url) in self.visits.iter().rev() {
                        if !seen_urls.insert(url.as_str()) {
                            continue;
                        }
                        if matches_text(title) || matches_text(url) {
                            rows.push((
                                format!("visit:{seq}"),
                                format!("History / {title}   {url}"),
                                Row::Visit(url.clone()),
                            ));
                            history_count += 1;
                            if history_count >= 40 {
                                break;
                            }
                        }
                    }
                }
                if !raw_query.is_empty() {
                    match odin_shell::address(raw_query) {
                        Ok(Some(candidate)) => {
                            if let Ok(url) = web_address(&candidate) {
                                rows.push((
                                    format!("address:{url}"),
                                    format!("Open address   {url}"),
                                    Row::Visit(url),
                                ));
                            }
                        }
                        Ok(None)
                            if self.workflow.is_none()
                                && !self.bench
                                && odin_shell::search(raw_query, None).is_ok() =>
                        {
                            let provider = self.provider.unwrap_or("Choose provider");
                            rows.push((
                                format!("search:{raw_query}"),
                                format!("Search the web for \"{raw_query}\"   {provider}"),
                                Row::Search(raw_query.to_owned()),
                            ));
                        }
                        _ => (),
                    }
                }
            }
            Panel::Settings => {
                for (i, label) in [
                    format!(
                        "Use host names for titles    {}",
                        if self.compact_titles { "On" } else { "Off" }
                    ),
                    format!(
                        "Remember history this session    {}",
                        if self.show_history { "On" } else { "Off" }
                    ),
                    "Clear session history".into(),
                    "Show pages excluded from cleanup again".into(),
                    format!(
                        "Search provider    {}",
                        self.provider.unwrap_or("Ask on first search")
                    ),
                    format!("Minimum tab width    {} px", self.minimum_tab_width),
                    format!(
                        "Show addresses in split headings    {}",
                        if self.separate_addresses { "On" } else { "Off" }
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    rows.push((format!("setting:{i}"), label, Row::Setting(i)));
                }
            }
            Panel::Cleanup => {
                let age = Duration::from_secs(3 * 24 * 60 * 60);
                let mut idle: Vec<_> = self.touched.iter().collect();
                idle.sort_unstable_by_key(|(_, instant)| **instant);
                for (id, time) in idle {
                    if time.elapsed() < age
                        || self.exclude.contains(id)
                        || self
                            .dismissed
                            .get(id)
                            .is_some_and(|when| when.elapsed() < age)
                        || !engine.ready(id)
                        || engine.edited(id)
                        || engine.visible(id)
                        || engine.keep(id) != Some("automatic")
                        || self.projects.iter().any(|project| {
                            project
                                .space
                                .tabs
                                .iter()
                                .any(|tab| tab.split() && tab.pages.contains(id))
                        })
                        || self.library.as_ref().is_some_and(|lib| {
                            lib.records().iter().any(|link| {
                                !link.bookmark && Some(link.url.as_str()) == engine.url(id)
                            })
                        })
                    {
                        continue;
                    }
                    rows.push((
                        format!("cleanup:{id}"),
                        label_for(id),
                        Row::Page(id.clone()),
                    ));
                }
            }
        }
        if !matches!(
            kind,
            Panel::Later | Panel::Bookmarks | Panel::Edit | Panel::Palette | Panel::Find
        ) && !query.is_empty()
        {
            rows.retain(|(_, label, _)| label.to_lowercase().contains(&query));
        }
        let panel = self.panel.as_mut()?;
        let mut items = Vec::with_capacity(rows.len());
        let mut entries = Vec::with_capacity(rows.len());
        for (id, label, row) in rows {
            items.push(RowItem {
                id: id.clone(),
                label,
            });
            entries.push((id, row));
        }
        panel.entries = entries;
        panel.selected = panel.selected.min(items.len().saturating_sub(1));
        Some(Section {
            kind,
            query: panel.query.clone(),
            items,
            selected: panel.selected,
            pinned: self.pinned,
        })
    }

    fn row(&self, id: &str) -> Result<(Panel, Row), String> {
        let panel = self.panel.as_ref().ok_or("No panel selected")?;
        let row = panel
            .entries
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, row)| row.clone())
            .ok_or("Choose an item first.")?;
        Ok((panel.kind, row))
    }

    pub(super) fn activate(
        &mut self,
        id: &str,
        window: &Window,
        engine: &mut Managed,
    ) -> Result<(), String> {
        let (kind, row) = self.row(id)?;
        match row {
            Row::Page(id) if kind == Panel::Cleanup => self.save(engine, &id)?,
            Row::Page(id) => {
                self.select(engine, &id)?;
            }
            Row::Project(index) => self.switch(index)?,
            Row::Link(key) => {
                self.reopen(engine, &key, false)?;
            }
            Row::Visit(url) => self.visit_url(engine, &url)?,
            Row::Closed(key) => self.reopen_closed(engine, Some(&key))?,
            Row::Search(query) => self.search_web(window, engine, &query, MenuAnchor::Query)?,
            Row::Command(cmd) => {
                self.close_panel(true);
                self.dispatch(cmd, window, engine)?;
            }
            Row::SetKeep(value) => {
                self.set_keep(engine, &self.id()?, value)?;
                self.close_panel(true);
                self.focus_current();
            }
            Row::Setting(index) => match index {
                0 => self.compact_titles = !self.compact_titles,
                1 => self.show_history = !self.show_history,
                2 if self.confirm_history_clear_modal(window, engine) => {
                    self.visits.clear();
                    self.closed.clear();
                }
                2 => (),
                3 => {
                    self.dismissed.clear();
                    self.exclude.clear();
                }
                4 => {
                    let mut choices = vec![MenuItem::marked(
                        "Ask on first search",
                        self.provider.is_none(),
                    )];
                    choices.extend(
                        odin_shell::PROVIDERS
                            .iter()
                            .map(|name| MenuItem::marked(*name, self.provider == Some(*name))),
                    );
                    if let Some(choice) =
                        self.choose_modal(window, engine, MenuAnchor::Accept, &choices)
                    {
                        self.provider = choice.checked_sub(1).map(|i| odin_shell::PROVIDERS[i]);
                    }
                }
                5 => {
                    self.minimum_tab_width = if self.minimum_tab_width >= 160 {
                        120
                    } else {
                        self.minimum_tab_width + 20
                    }
                }
                6 => self.separate_addresses = !self.separate_addresses,
                _ => return Err("Unknown setting".into()),
            },
            Row::Submit => self.submit()?,
        }
        if kind == Panel::Settings {
            self.changed();
        }
        Ok(())
    }

    pub(super) fn remove(
        &mut self,
        id: &str,
        window: &Window,
        engine: &mut Managed,
    ) -> Result<(), String> {
        if let Ok((_, Row::Link(link_id))) = self.row(id) {
            if self.library().is_ok_and(|lib| lib.get(&link_id).is_ok()) {
                self.flush_pending_checkpoint(engine);
            }
        }
        self.remove_with(id, |title, url| window.confirm_removal(title, url))
    }

    pub(super) fn remove_with(
        &mut self,
        id: &str,
        confirm: impl FnOnce(&str, &str) -> bool,
    ) -> Result<(), String> {
        match self.row(id)? {
            (Panel::Cleanup, Row::Page(page_id)) => {
                self.dismissed.insert(page_id, Instant::now());
            }
            (_, Row::Link(link_id)) => {
                let item = self.library()?.get(&link_id)?.clone();
                if confirm(&item.title, &item.url) {
                    self.library_mut()?.remove(&link_id)?;
                    self.attempts.retain(|_, a| a.entry != link_id);
                }
            }
            _ => return Err("No saved item selected".into()),
        }
        Ok(())
    }

    pub(super) fn edit(
        &mut self,
        id: &str,
        window: &Window,
        engine: &mut Managed,
    ) -> Result<(), String> {
        match self.row(id)? {
            (Panel::Resources, Row::Page(id)) => {
                let current = engine.keep(&id);
                let choices = [
                    ("Automatic", "automatic"),
                    ("Keep loaded", "keep_loaded"),
                    ("Keep running", "keep_running"),
                ]
                .map(|(label, value)| MenuItem::marked(label, current == Some(value)));
                if let Some(i) = self.choose_modal(window, engine, MenuAnchor::Organize, &choices) {
                    self.set_keep(engine, &id, ["automatic", "keep_loaded", "keep_running"][i])?;
                }
            }
            (Panel::Cleanup, Row::Page(id)) => {
                self.exclude.insert(id);
            }
            (_, Row::Link(id)) => {
                let item = self.library()?.get(&id)?;
                let text = format!("{} | {}", item.folder.join("/"), item.tags.join(", "));
                self.editor(Edit::Organize(id), text);
            }
            _ => return Err("No saved item selected".into()),
        }
        Ok(())
    }

    fn submit(&mut self) -> Result<(), String> {
        let panel = self.panel.as_ref().ok_or("No editor")?;
        let edit = panel.edit.clone().ok_or("No edit in progress")?;
        let input = panel.query.trim().to_owned();
        let name: String = input.chars().take(48).collect();
        match edit {
            Edit::Name | Edit::RenameProject if name.is_empty() => {
                return Err("Enter a workspace name".into())
            }
            Edit::Name => {
                self.projects.push(Project::new(name));
                self.return_panel = None;
                return self.switch(self.projects.len() - 1);
            }
            Edit::RenameProject => self.projects[self.active].name = name,
            Edit::Group(id) => self.space_mut().apply(Action::Group {
                id,
                group: Some(canonical_name(&input)?),
            })?,
            Edit::RenameGroup(group) => self.space_mut().apply(Action::RenameGroup {
                group,
                replacement: Some(canonical_name(&input)?),
            })?,
            Edit::Add(bookmark) => {
                let url = super::actions::resolve(&input)?;
                self.library_mut()?.add(&url, &url, bookmark, None)?;
            }
            Edit::Organize(key) => {
                let (folder, tags) = input.split_once('|').unwrap_or((&input, ""));
                self.library_mut()?.edit(&key, |link| {
                    link.folder = folder
                        .split('/')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    link.tags.clear();
                    for tag in tags.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        if !link.tags.iter().any(|v| v == tag) {
                            link.tags.push(tag.to_owned());
                        }
                    }
                })?;
            }
        }
        self.changed();
        if let Some(panel) = self.return_panel.take() {
            self.show_panel(panel);
        } else {
            self.close_panel(true);
            self.focus_current();
        }
        Ok(())
    }

    fn switch(&mut self, index: usize) -> Result<(), String> {
        if index >= self.projects.len() {
            return Err("No such workspace".into());
        }
        self.active = index;
        self.close_panel(true);
        if self.current().is_none() {
            self.dashboard(None)?;
        } else {
            self.focus_current();
        }
        Ok(())
    }

    pub(super) fn project_menu(
        &mut self,
        window: &Window,
        engine: &mut Managed,
    ) -> Result<(), String> {
        let mut options: Vec<MenuItem> = self
            .projects
            .iter()
            .enumerate()
            .map(|(i, p)| {
                MenuItem::marked(
                    format!("{}  ({})", p.name, p.space.tabs.len()),
                    i == self.active,
                )
            })
            .collect();
        let n = options.len();
        options.extend([
            MenuItem::plain("New workspace…"),
            MenuItem::plain("Rename workspace…"),
        ]);
        options.extend(
            self.projects
                .iter()
                .map(|p| MenuItem::plain(format!("Move this tab to {}", p.name))),
        );
        let Some(index) = self.choose_modal(window, engine, MenuAnchor::Projects, &options) else {
            return Ok(());
        };
        if index < n {
            return self.switch(index);
        }
        if index == n {
            self.editor(Edit::Name, String::new());
        } else if index == n + 1 {
            self.editor(Edit::RenameProject, self.projects[self.active].name.clone());
        } else {
            let next = index - n - 2;
            if next == self.active || next >= n {
                return Ok(());
            }
            let id = self.id()?;
            let (source, dest) = self.space().transfer(&self.projects[next].space, &id)?;
            *self.space_mut() = source;
            self.projects[next].space = dest;
            if self.current().is_none() {
                self.dashboard(None)?;
            } else {
                self.focus_current();
            }
        }
        Ok(())
    }

    pub(super) fn menu(
        &mut self,
        window: &Window,
        engine: &mut Managed,
        anchor: MenuAnchor,
    ) -> Result<(), String> {
        let id = self.id()?;
        let pin = self.space().current().map(|tab| tab.pin);
        let choices = menu_items(engine.keep(&id), pin, self.space().peer().is_some());
        let Some(index) = self.choose_modal(window, engine, anchor, &choices) else {
            return Ok(());
        };
        let cmd = match index {
            0 => Command::New,
            1 => Command::Close,
            2 => Command::Palette,
            3 => Command::Overview,
            4 => Command::Library,
            5 => Command::Save,
            6 => Command::Panel(Panel::Bookmarks),
            7 => Command::History,
            8..=10 => {
                return self.set_keep(
                    engine,
                    &id,
                    ["automatic", "keep_loaded", "keep_running"][index - 8],
                )
            }
            14 => Command::Group,
            16 | 17 => Command::Reorder(if index == 16 { -1 } else { 1 }),
            11..=13 | 15 => {
                let op = match index {
                    11..=13 => Action::Pin {
                        id,
                        pin: [Pin::Project, Pin::Profile, Pin::None][index - 11],
                    },
                    _ => Action::Fold {
                        group: self
                            .space()
                            .current()
                            .and_then(|t| t.group.clone())
                            .ok_or("Choose a grouped tab first")?,
                    },
                };
                self.space_mut().apply(op)?;
                self.changed();
                return Ok(());
            }
            18 => Command::Split,
            19 => Command::Pane,
            20 => Command::Divider(0),
            21 => Command::Panel(Panel::Cleanup),
            22 => Command::Settings,
            25 => Command::Panel(Panel::Resources),
            26 => Command::Info,
            27 => Command::ClosePane,
            23 | 24 => {
                let group = self
                    .space()
                    .current()
                    .and_then(|t| t.group.clone())
                    .ok_or("Choose a grouped tab first.")?;
                if index == 23 {
                    self.editor(Edit::RenameGroup(group.clone()), group);
                } else {
                    self.space_mut().apply(Action::RenameGroup {
                        group,
                        replacement: None,
                    })?;
                    self.changed();
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.dispatch(cmd, window, engine)
    }
}

pub(super) fn menu_items(keep: Option<&str>, pin: Option<Pin>, split: bool) -> Vec<MenuItem> {
    let mut choices = vec![
        MenuItem::plain("New tab\tCtrl+T"),
        MenuItem::plain("Close tab\tCtrl+W"),
        MenuItem::plain("Commands\tCtrl+Shift+P"),
        MenuItem::plain("Tab overview\tCtrl+Shift+O"),
        MenuItem::plain("Visit Later\tCtrl+Alt+S"),
        MenuItem::plain("Save this page\tCtrl+Shift+D"),
        MenuItem::plain("Bookmarks"),
        MenuItem::plain("History\tCtrl+H"),
        MenuItem::marked("Automatic", keep == Some("automatic")),
        MenuItem::marked("Keep loaded", keep == Some("keep_loaded")),
        MenuItem::marked("Keep running", keep == Some("keep_running")),
        MenuItem::marked("Pin to workspace", pin == Some(Pin::Project)),
        MenuItem::marked("Share pin across workspaces", pin == Some(Pin::Profile)),
        MenuItem::marked("Unpin", pin == Some(Pin::None)),
        MenuItem::plain("Group this tab…\tCtrl+Shift+G"),
        MenuItem::plain("Fold or expand group"),
        MenuItem::plain("Move tab left"),
        MenuItem::plain("Move tab right"),
        MenuItem::plain("Link or unlink panes\tCtrl+Shift+S"),
        MenuItem::plain("Focus other pane\tCtrl+Alt+P"),
        MenuItem::plain("Reset divider"),
        MenuItem::plain("Suggested cleanup"),
        MenuItem::plain("Settings"),
        MenuItem::plain("Rename group…"),
        MenuItem::plain("Ungroup all tabs in this group"),
        MenuItem::plain("Resources\tCtrl+Alt+R"),
        MenuItem::plain("Tab information\tCtrl+Alt+I"),
    ];
    if split {
        choices.push(MenuItem::plain("Close active pane"));
    }
    choices
}

fn format_link(link: &crate::library::Link) -> String {
    let mut label = link.title.clone();
    if !link.folder.is_empty() {
        label = format!("{} / {label}", link.folder.join("/"));
    }
    if !link.tags.is_empty() {
        label.push_str(&format!("   #{}", link.tags.join(" #")));
    }
    label
}

pub(super) fn keep_label(engine: &Managed, id: &str) -> &'static str {
    match engine.keep(id) {
        Some("keep_running") => "Keep running",
        Some("keep_loaded") => "Keep loaded",
        _ => "Automatic",
    }
}

fn canonical_name(value: &str) -> Result<String, String> {
    use windows_sys::Win32::Globalization::{NormalizationC, NormalizeString};
    if value.is_empty() {
        return Ok(String::new());
    }
    let source: Vec<u16> = value.encode_utf16().collect();
    let n = source.len() as i32;
    let capacity =
        unsafe { NormalizeString(NormalizationC, source.as_ptr(), n, std::ptr::null_mut(), 0) };
    if capacity <= 0 {
        return Err("Cannot normalize the group name.".into());
    }
    let mut buffer = vec![0; capacity as usize];
    let len = unsafe {
        NormalizeString(
            NormalizationC,
            source.as_ptr(),
            n,
            buffer.as_mut_ptr(),
            capacity,
        )
    };
    if len <= 0 {
        return Err("Invalid group name.".into());
    }
    String::from_utf16(&buffer[..len as usize]).map_err(|e| e.to_string())
}

#[test]
fn equivalent_group_names_share_an_identity_before_truncation() {
    let name = format!("{}e\u{301}", "x".repeat(47));
    let result = canonical_name(&name).unwrap();
    assert_eq!(result, format!("{}é", "x".repeat(47)));
    assert_eq!(canonical_name("").unwrap(), "");
}
