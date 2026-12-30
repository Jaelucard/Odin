use super::*;
use odin_shell::Safety;

pub(super) fn confirms_link<E: SessionEngine>(
    engine: &E,
    id: &str,
    item: &crate::library::Link,
) -> bool {
    match &item.read_identity {
        Some(expected) => engine.read_identity(id).as_ref() == Some(expected),
        None => engine.verified(id),
    }
}

pub(super) trait RetryEngine {
    fn ids(&self) -> Vec<String>;
    fn ready(&self, id: &str) -> bool;
    fn visible(&self, id: &str) -> bool;
    fn url(&self, id: &str) -> Option<&str>;
    fn title(&self, id: &str) -> Option<&str>;
    fn keep(&self, id: &str) -> Option<&str>;
    fn generation(&self, id: &str) -> Option<u64>;
    fn failure(&self, id: &str) -> Option<&str>;
    fn edited(&self, id: &str) -> bool;
    fn review_address(&self, id: &str) -> bool;
    fn needs_restore(&self, id: &str) -> bool;
    fn has_saved_restore(&self, id: &str) -> bool;
    fn can_retry_ordinary(&self, id: &str) -> bool;
    fn open(&mut self, id: &str, url: &str, task: Option<&Value>) -> Result<(), String>;
    fn restore(&mut self, id: &str) -> Result<(), String>;
    fn retry_ordinary(&mut self, id: &str) -> Result<(), String>;
    fn load(&self, id: &str) -> Option<&str>;
}

impl RetryEngine for Managed {
    fn ids(&self) -> Vec<String> {
        Managed::ids(self)
    }
    fn ready(&self, id: &str) -> bool {
        Managed::ready(self, id)
    }
    fn visible(&self, id: &str) -> bool {
        Managed::visible(self, id)
    }
    fn url(&self, id: &str) -> Option<&str> {
        Managed::url(self, id)
    }
    fn title(&self, id: &str) -> Option<&str> {
        Managed::title(self, id)
    }
    fn keep(&self, id: &str) -> Option<&str> {
        Managed::keep(self, id)
    }
    fn generation(&self, id: &str) -> Option<u64> {
        Managed::generation(self, id)
    }
    fn failure(&self, id: &str) -> Option<&str> {
        Managed::failure(self, id)
    }
    fn edited(&self, id: &str) -> bool {
        Managed::edited(self, id)
    }
    fn review_address(&self, id: &str) -> bool {
        Managed::review_address(self, id)
    }
    fn needs_restore(&self, id: &str) -> bool {
        Managed::needs_restore(self, id)
    }
    fn has_saved_restore(&self, id: &str) -> bool {
        Managed::has_saved_restore(self, id)
    }
    fn can_retry_ordinary(&self, id: &str) -> bool {
        Managed::can_retry_ordinary(self, id)
    }
    fn open(&mut self, id: &str, url: &str, task: Option<&Value>) -> Result<(), String> {
        Managed::open(self, id, url, task)
    }
    fn restore(&mut self, id: &str) -> Result<(), String> {
        Managed::restore(self, id)
    }
    fn retry_ordinary(&mut self, id: &str) -> Result<(), String> {
        Managed::retry_ordinary(self, id)
    }
    fn load(&self, id: &str) -> Option<&str> {
        Managed::load(self, id)
    }
}

pub(super) fn resolve(raw: &str) -> Result<String, String> {
    let candidate = odin_shell::address(raw)?
        .ok_or("Enter a web address. Ctrl+Shift+P searches local commands.")?;
    web_address(&candidate)
}

impl Product {
    pub(super) fn library(&self) -> Result<&Library, String> {
        self.library
            .as_ref()
            .ok_or("The saved library is unavailable.".into())
    }

    pub(super) fn library_mut(&mut self) -> Result<&mut Library, String> {
        self.library
            .as_mut()
            .ok_or("The saved library is unavailable.".into())
    }

    pub(super) fn choose_modal(
        &mut self,
        window: &Window,
        engine: &mut Managed,
        anchor: MenuAnchor,
        items: &[MenuItem],
    ) -> Option<usize> {
        self.flush_pending_checkpoint(engine);
        window.choose(items, &anchor)
    }

    pub(super) fn discard_edits_modal(&mut self, window: &Window, engine: &mut Managed) -> bool {
        self.flush_pending_checkpoint(engine);
        window.discard_edits()
    }

    pub(super) fn details_modal(&mut self, window: &Window, engine: &mut Managed, text: &str) {
        self.flush_pending_checkpoint(engine);
        window.details(text);
    }

    pub(super) fn confirm_history_clear_modal(
        &mut self,
        window: &Window,
        engine: &mut Managed,
    ) -> bool {
        self.flush_pending_checkpoint(engine);
        window.confirm_history_clear()
    }

    pub(super) fn find_matching_page_with<E: RetryEngine>(
        &self,
        engine: &E,
        url: &str,
        exclude: Option<&str>,
    ) -> Option<String> {
        let order = std::iter::once(self.active)
            .chain((0..self.projects.len()).filter(|&index| index != self.active));
        for index in order {
            for tab in &self.projects[index].space.tabs {
                for page_id in &tab.pages {
                    if exclude == Some(page_id.as_str()) {
                        continue;
                    }
                    if engine.generation(page_id).is_some()
                        && engine.url(page_id) == Some(url)
                        && !engine.review_address(page_id)
                        && engine.failure(page_id).is_none()
                        && self
                            .attempts
                            .get(page_id)
                            .is_none_or(|attempt| attempt.failure.is_none())
                    {
                        return Some(page_id.clone());
                    }
                }
            }
        }
        None
    }

    pub(super) fn visit_url(&mut self, engine: &mut Managed, url: &str) -> Result<(), String> {
        self.visit_url_with(engine, url)
    }

    pub(super) fn visit_url_with<E: RetryEngine>(
        &mut self,
        engine: &mut E,
        raw: &str,
    ) -> Result<(), String> {
        let url = web_address(raw)?;
        if let Some(existing) = self.find_matching_page_with(engine, &url, None) {
            self.select_page(&existing)?;
            self.inform("Switched to the open tab.");
            return Ok(());
        }
        if let Some(id) = self
            .current()
            .filter(|id| engine.generation(id).is_none())
            .map(str::to_owned)
        {
            engine.open(&id, &url, None)?;
            self.close_panel(false);
            self.focus_current();
            return Ok(());
        }
        self.open_with(engine, &identifier()?, &url, None)
    }

    pub(super) fn resolve_search(
        &mut self,
        window: &Window,
        engine: &mut Managed,
        raw: &str,
        anchor: MenuAnchor,
    ) -> Result<Option<String>, String> {
        if self.workflow.is_some() || self.bench {
            return Err("Enter a web address.".into());
        }
        let query = raw.trim();
        if let Some(url) = odin_shell::search(query, self.provider)? {
            return Ok(Some(url));
        }
        let choices: Vec<MenuItem> = odin_shell::PROVIDERS
            .iter()
            .map(|name| MenuItem::plain(format!("Search with {name}")))
            .collect();
        let Some(choice) = self.choose_modal(window, engine, anchor, &choices) else {
            return Ok(None);
        };
        self.provider = Some(odin_shell::PROVIDERS[choice]);
        let url =
            odin_shell::search(query, self.provider)?.ok_or("Search provider not selected")?;
        Ok(Some(url))
    }

    pub(super) fn search_web(
        &mut self,
        window: &Window,
        engine: &mut Managed,
        raw: &str,
        anchor: MenuAnchor,
    ) -> Result<(), String> {
        let Some(url) = self.resolve_search(window, engine, raw, anchor)? else {
            return Ok(());
        };
        self.visit_url(engine, &url)
    }

    fn address(&mut self, window: &Window, engine: &mut Managed, raw: &str) -> Result<(), String> {
        let url = match odin_shell::address(raw)? {
            Some(candidate) => web_address(&candidate)?,
            None => {
                let Some(url) = self.resolve_search(window, engine, raw, MenuAnchor::Address)?
                else {
                    return Ok(());
                };
                url
            }
        };
        let id = self.id()?;
        if let Some(other) = self.find_matching_page_with(engine, &url, Some(&id)) {
            self.select(engine, &other)?;
            self.inform("Switched to the open tab.");
            return Ok(());
        }
        if engine.generation(&id).is_none() {
            engine.open(&id, &url, None)?;
        } else if engine.needs_restore(&id) {
            if !engine.review_address(&id) && engine.url(&id) == Some(url.as_str()) {
                engine.restore(&id)?;
            } else {
                self.open(engine, &identifier()?, &url, None)?;
            }
        } else {
            if engine.edited(&id) && !self.discard_edits_modal(window, engine) {
                self.focus_current();
                return Ok(());
            }
            engine.navigate(&id, "navigate", Some(&url))?;
            self.attempts.remove(&id);
        }
        self.close_panel(false);
        self.focus_current();
        Ok(())
    }

    pub(super) fn review(&mut self, engine: &Managed, id: &str) -> Result<String, String> {
        if !engine.review_address(id) {
            return Err("A saved address is required".into());
        }
        let url = engine.url(id).ok_or("No address")?.to_owned();
        self.dashboard(Some(url))
    }

    pub(super) fn set_keep(
        &mut self,
        engine: &mut Managed,
        id: &str,
        value: &str,
    ) -> Result<(), String> {
        engine.set_keep(id, value)?;
        self.changed();
        Ok(())
    }

    pub(super) fn split(&mut self, engine: &mut Managed, other: &str) -> Result<(), String> {
        let id = self.id()?;
        for key in [id.as_str(), other] {
            if engine.generation(key).is_none() || engine.review_address(key) {
                return Err("Choose two web pages in this workspace.".into());
            }
        }
        self.space_mut().apply(Action::Split { id: other.into() })?;
        engine.set_split(&id, true)?;
        engine.set_split(other, true)?;
        self.focus_current();
        Ok(())
    }

    pub(super) fn unlink(&mut self, engine: &mut Managed) -> Result<(), String> {
        let ids = self.space().current().ok_or("Missing tab")?.pages.clone();
        self.space_mut().apply(Action::Unlink)?;
        for id in ids {
            engine.set_split(&id, false)?;
        }
        self.focus_current();
        Ok(())
    }

    pub fn move_divider(&mut self, ratio: f64) -> Result<(), String> {
        self.space_mut().apply(Action::Ratio {
            ratio: ratio.clamp(0.0, 1.0),
        })?;
        self.changed();
        Ok(())
    }

    pub fn cycle(&mut self, delta: i32) -> Result<(), String> {
        self.space_mut().apply(Action::Cycle { delta })?;
        self.focus_current();
        Ok(())
    }

    pub fn select_index(&mut self, index: usize) -> Result<(), String> {
        if index >= 9 {
            return Ok(());
        }
        let targets = self.strip_targets();
        if targets.is_empty() {
            return Ok(());
        }
        let position = if index == 8 { targets.len() - 1 } else { index };
        let Some(target) = targets.get(position) else {
            return Ok(());
        };
        match target {
            StripTarget::Tab(id) => self.select_page(id),
            StripTarget::FoldedGroup(group) => self.expand_and_select_group(group),
        }
    }

    fn bookmark(&mut self, engine: &Managed) -> Result<(), String> {
        let id = self.id()?;
        let url = engine.url(&id).ok_or("Open a web page first")?;
        let key = self
            .library()?
            .records()
            .iter()
            .find(|r| r.bookmark && r.url == url)
            .map(|r| r.id.clone());
        if let Some(key) = key {
            self.library_mut()?.remove(&key)?;
            self.inform("Bookmark removed.");
        } else {
            let label = self.label(engine, &id);
            self.library_mut()?.add(url, &label, true, None)?;
            self.inform("Bookmark added.");
        }
        Ok(())
    }

    pub(super) fn save(&mut self, engine: &mut Managed, id: &str) -> Result<(), String> {
        let project = self.locate(id).ok_or("Unknown tab")?;
        let split = self.projects[project]
            .space
            .tabs
            .iter()
            .any(|t| t.split() && t.pages.iter().any(|p| p == id));
        if split {
            return Err("Unlink the two panes before saving one.".into());
        }
        let url = engine.url(id).ok_or("Open a web page first")?.to_owned();
        let generation = engine.generation(id).ok_or("Page not found")?;
        let label = engine.title(id).unwrap_or(&url).to_string();
        let candidate = engine.archive_eligible(id);
        let identity = engine.read_identity(id).filter(|_| candidate);
        let key = self.library_mut()?.save(
            &url,
            &label,
            false,
            candidate.then_some((id, generation)),
            identity,
        )?;
        let saved = self.library()?.get(&key)?;
        let committed =
            saved.confirms(id, generation, &url) && saved.read_identity == engine.read_identity(id);
        let gate = Safety {
            ready: engine.ready(id),
            protected: engine.edited(id),
            automatic: engine.keep(id) == Some("automatic"),
            split,
            link_only: !candidate,
            persisted: committed,
            confirmed: engine.archive_eligible(id),
            unchanged: engine.generation(id) == Some(generation) && engine.url(id) == Some(&url),
            ..Default::default()
        };
        if gate.decide().close {
            self.close(engine, id)?;
            self.inform("Saved to Visit Later.");
        } else {
            self.inform("Link saved. The page stays open to protect your work.");
        }
        Ok(())
    }

    pub(super) fn reopen(
        &mut self,
        engine: &mut Managed,
        entry: &str,
        retry: bool,
    ) -> Result<String, String> {
        self.reopen_with(engine, entry, retry)
    }

    pub(super) fn reopen_with<E: RetryEngine>(
        &mut self,
        engine: &mut E,
        entry: &str,
        retry: bool,
    ) -> Result<String, String> {
        let item = self.library()?.get(entry)?.clone();
        if !retry {
            let prior = self
                .attempts
                .iter()
                .find(|(_, a)| a.entry == entry)
                .map(|(id, _)| id.clone());
            if let Some(existing) = prior.or_else(|| {
                engine
                    .ids()
                    .into_iter()
                    .find(|id| engine.url(id) == Some(&item.url) && engine.ready(id))
            }) {
                self.select_with(engine, &existing)?;
                if self
                    .attempts
                    .get(&existing)
                    .is_some_and(|a| a.failure.is_some())
                {
                    self.inform_retry(
                        &existing,
                        "The saved page is already open. The link stays in your library. Press F5 or click here to retry in a new tab.",
                    );
                } else {
                    self.inform("The saved page is already open. The link stays in your library.");
                }
                return Ok(existing);
            }
        }
        let id = identifier()?;
        self.open_with(engine, &id, &item.url, None)?;
        self.clear_notice();
        if !item.bookmark && !item.permanent {
            self.attempts.insert(
                id.clone(),
                Attempt {
                    entry: entry.to_string(),
                    generation: engine.generation(&id).ok_or("Missing page")?,
                    failure: None,
                    checkpoint_pending_url: None,
                    loaded_url: None,
                },
            );
        }
        Ok(id)
    }

    fn open_with<E: RetryEngine>(
        &mut self,
        engine: &mut E,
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

    fn select_with<E: RetryEngine>(&mut self, engine: &E, id: &str) -> Result<bool, String> {
        let project = self.locate(id).ok_or("Unknown tab")?;
        let unloaded = engine.load(id) == Some("unloaded");
        self.projects[project]
            .space
            .apply(Action::Select { id: id.to_owned() })?;
        self.active = project;
        self.close_panel(false);
        self.focus_current();
        Ok(unloaded)
    }

    pub(super) fn retry_entry(&mut self, engine: &mut Managed, id: &str) -> Result<String, String> {
        self.retry_entry_with(engine, id)
    }

    pub(super) fn retry_entry_with<E: RetryEngine>(
        &mut self,
        engine: &mut E,
        id: &str,
    ) -> Result<String, String> {
        let (entry, generation, had_attempt_failure, had_pending_checkpoint) = {
            let attempt = self
                .attempts
                .get(id)
                .ok_or("No saved page for this attempt")?;
            if self.current() != Some(id)
                || (engine.failure(id).is_none() && attempt.failure.is_none())
            {
                return Err("Select a failed attempt first".into());
            }
            (
                attempt.entry.clone(),
                attempt.generation,
                attempt.failure.is_some(),
                attempt.checkpoint_pending_url.is_some(),
            )
        };
        let item = self.library()?.get(&entry)?.clone();
        let can_retry_in_place = !had_attempt_failure
            && !had_pending_checkpoint
            && !item.bookmark
            && !item.permanent
            && !engine.ready(id)
            && engine.failure(id).is_some()
            && !engine.edited(id)
            && !engine.review_address(id)
            && !engine.needs_restore(id)
            && engine.can_retry_ordinary(id)
            && engine.generation(id) == Some(generation)
            && engine.url(id) == Some(item.url.as_str());
        if can_retry_in_place {
            engine.retry_ordinary(id)?;
            let next_generation = engine
                .generation(id)
                .filter(|&next| next > generation)
                .ok_or("Retry did not advance the page generation")?;
            if let Some(attempt) = self.attempts.get_mut(id) {
                attempt.generation = next_generation;
                attempt.failure = None;
                attempt.checkpoint_pending_url = None;
                attempt.loaded_url = None;
            }
            self.clear_notice();
            self.close_panel(false);
            self.focus_current();
            return Ok(id.to_owned());
        }
        let replacement = self.reopen_with(engine, &entry, true)?;
        self.attempts.remove(id);
        Ok(replacement)
    }

    pub(super) fn finish_reopen(&mut self, engine: &mut Managed, id: &str) -> Result<(), String> {
        self.finish_reopen_with(engine, id)
    }

    pub(super) fn finish_reopen_with<E: SessionEngine>(
        &mut self,
        engine: &mut E,
        id: &str,
    ) -> Result<(), String> {
        let Some(attempt) = self.attempts.get(id) else {
            return Ok(());
        };
        let key = attempt.entry.clone();
        let generation = attempt.generation;
        let item = self.library()?.get(&key)?.clone();
        let verified = |product: &Self, engine: &E| {
            product.locate(id).is_some()
                && product
                    .attempts
                    .get(id)
                    .is_some_and(|a| a.entry == key && a.generation == generation)
                && engine.ready(id)
                && engine.generation(id) == Some(generation)
                && !item.permanent
                && !item.bookmark
                && engine.url(id) == Some(&item.url)
                && confirms_link(engine, id, &item)
                && !engine.edited(id)
        };
        let settled_url = |engine: &E| {
            (engine.ready(id) && engine.generation(id) == Some(generation))
                .then(|| engine.url(id).map(str::to_owned))
                .flatten()
        };
        if !verified(self, engine) {
            if let Some(a) = self.attempts.get_mut(id) {
                a.checkpoint_pending_url = None;
                a.loaded_url = settled_url(engine);
                a.failure = Some(
                    "The page could not be verified. The saved link is still available.".into(),
                );
            }
            return Ok(());
        }
        if let Err(error) =
            self.commit_reopen_session(engine, id, generation, &item.url, Instant::now())
        {
            if let Some(a) = self.attempts.get_mut(id) {
                a.checkpoint_pending_url = Some(item.url.clone());
                a.loaded_url = settled_url(engine);
                a.failure = Some(
                    "The page opened, but session changes could not be confirmed. The saved link is still available."
                        .into(),
                );
            }
            self.inform_checkpoint_error(&error);
            return Ok(());
        }
        if !verified(self, engine)
            || self.library().ok().and_then(|lib| lib.get(&key).ok()) != Some(&item)
        {
            if let Some(a) = self.attempts.get_mut(id) {
                a.checkpoint_pending_url = None;
                a.loaded_url = settled_url(engine);
                a.failure = Some(
                    "The page could not be verified. The saved link is still available.".into(),
                );
            }
            return Ok(());
        }
        match self.library_mut()?.remove(&key) {
            Ok(()) => {
                self.attempts.remove(id);
                self.inform("Restored from Visit Later.");
            }
            Err(error) => {
                if let Some(a) = self.attempts.get_mut(id) {
                    a.checkpoint_pending_url = None;
                    a.loaded_url = settled_url(engine);
                    a.failure = Some(
                        "The page opened, but the library update failed. The saved link is still available."
                            .into(),
                    );
                }
                self.inform(error);
            }
        }
        Ok(())
    }

    fn primary(&mut self, engine: &mut Managed) -> Result<(), String> {
        self.primary_with(engine)
    }

    pub(super) fn primary_with<E: RetryEngine>(&mut self, engine: &mut E) -> Result<(), String> {
        let id = self.id()?;
        if engine.review_address(&id) {
            let url = engine.url(&id).ok_or("No address")?.to_owned();
            self.dashboard(Some(url))?;
        } else if engine.generation(&id).is_none() {
            self.show_panel(Panel::Later);
        } else if engine.needs_restore(&id) || engine.has_saved_restore(&id) {
            engine.restore(&id)?;
            self.focus_current();
        } else if self.attempts.contains_key(&id) {
            self.retry_entry_with(engine, &id)?;
        } else if engine.failure(&id).is_some() {
            if engine.edited(&id) {
                return Err("Retry paused to protect unsaved edits in this tab.".into());
            }
            if engine.can_retry_ordinary(&id) {
                engine.retry_ordinary(&id)?;
                self.focus_current();
            } else if let Some(url) = engine.url(&id).map(str::to_owned) {
                self.dashboard(Some(url))?;
            }
        }
        Ok(())
    }

    pub(super) fn dismiss(&mut self) {
        if self.panel.as_ref().is_some_and(|p| p.kind == Panel::Edit) {
            if self.pinned {
                if let Some(previous) = self.return_panel.take().filter(|p| p.rail()) {
                    self.show_panel(previous);
                    self.focus_page();
                    return;
                }
            }
            self.return_panel = None;
            self.panel = None;
        } else {
            self.close_panel(false);
        }
        self.focus_page();
    }

    pub(super) fn reload_retries(&self, id: &str, engine_failed: bool) -> bool {
        engine_failed || self.attempts.get(id).is_some_and(|a| a.failure.is_some())
    }

    pub(super) fn reopen_closed<E: RetryEngine>(
        &mut self,
        engine: &mut E,
        key: Option<&str>,
    ) -> Result<(), String> {
        let index = self
            .closed
            .iter()
            .rposition(|(id, _, _)| key.is_none_or(|k| id == k))
            .ok_or("No recently closed page is available to reopen.")?;
        let url = web_address(&self.closed[index].2)?;
        self.open_with(engine, &identifier()?, &url, None)?;
        self.closed.remove(index);
        Ok(())
    }

    pub fn dispatch(
        &mut self,
        command: Command,
        window: &Window,
        engine: &mut Managed,
    ) -> Result<(), String> {
        self.dirty = true;
        if !matches!(command, Command::Filter(_)) {
            self.clear_notice();
        }
        match command {
            Command::Find => self.start_find(engine)?,
            Command::FindStep(delta) => self.find_step(engine, delta)?,
            Command::LinkAt(x, y, menu) => self.link_at(window, engine, x, y, menu)?,
            Command::New => {
                self.dashboard(None)?;
            }
            Command::ReopenClosed => self.reopen_closed(engine, None)?,
            Command::Close | Command::ClosePane => {
                let mut pages = if command == Command::ClosePane {
                    vec![self.id()?]
                } else {
                    self.space().current().ok_or("Missing tab")?.pages.clone()
                };
                if !pages.iter().any(|id| engine.edited(id))
                    || self.discard_edits_modal(window, engine)
                {
                    pages.sort_by_key(|id| self.current() == Some(id.as_str()));
                    for id in pages {
                        let closed = (self.show_history && !self.bench && engine.can_reopen(&id))
                            .then(|| {
                                (
                                    id.clone(),
                                    self.label(engine, &id),
                                    engine.url(&id).unwrap_or_default().to_owned(),
                                )
                            });
                        self.close(engine, &id)?;
                        if let Some(entry) = closed {
                            self.closed.push(entry);
                            if self.closed.len() > 25 {
                                self.closed.remove(0);
                            }
                        }
                    }
                }
            }
            Command::Group => {
                let tab = self.space().current().ok_or("Missing tab")?;
                self.editor(
                    Edit::Group(tab.active.clone()),
                    tab.group.clone().unwrap_or_default(),
                );
            }
            Command::Reorder(delta) => {
                let id = self.id()?;
                self.space_mut().apply(Action::Reorder { id, delta })?;
                self.changed();
            }
            Command::Back | Command::Forward | Command::Reload => {
                let id = self.id()?;
                let op = match command {
                    Command::Back => "back",
                    Command::Forward => "forward",
                    _ => "reload",
                };
                if op == "reload" && self.reload_retries(&id, engine.failure(&id).is_some()) {
                    self.primary(engine)?;
                } else {
                    if engine.edited(&id) && !self.discard_edits_modal(window, engine) {
                        return Ok(());
                    }
                    engine.navigate(&id, op, None)?;
                    self.attempts.remove(&id);
                    self.focus_current();
                }
            }
            Command::Location(value) => self.address(window, engine, &value)?,
            Command::FocusAddress => self.focus = Some(Focus::Address(None)),
            Command::Bookmark => self.bookmark(engine)?,
            Command::Save => self.save(engine, &self.id()?)?,
            Command::Menu => self.menu(window, engine, MenuAnchor::More)?,
            Command::ContextMenu => self.menu(window, engine, MenuAnchor::Context)?,
            Command::TabMenu(id) => {
                self.select(engine, &id)?;
                self.menu(window, engine, MenuAnchor::Tab(id))?;
            }
            Command::Projects => self.project_menu(window, engine)?,
            Command::Overview => self.show_panel(Panel::Overview),
            Command::Palette => self.show_panel(Panel::Palette),
            Command::Panel(panel) => self.show_panel(panel),
            Command::Library => self.show_panel(Panel::Later),
            Command::History => self.show_panel(Panel::History),
            Command::Info => {
                let id = self.id()?;
                let url = engine
                    .url(&id)
                    .ok_or("Open a web page to view its information.")?;
                let edits = if engine.edited(&id) {
                    "Edits detected. The draft is not backed up."
                } else {
                    "No edits detected."
                };
                let protection = if engine.verified(&id) {
                    "Verified local fixture"
                } else if engine.read_identity(&id).is_some() {
                    "Read-only page"
                } else {
                    "Unverified web page"
                };
                let text = format!(
                    "{}\n\n{}\n\n{}  ·  {}\n{}\n\nRAM and CPU by tab are unavailable.",
                    self.label(engine, &id),
                    url,
                    protection,
                    super::panels::keep_label(engine, &id),
                    edits
                );
                self.details_modal(window, engine, &text);
            }
            Command::Settings => self.show_panel(Panel::Settings),
            Command::Split => {
                if self.space().peer().is_some() {
                    self.unlink(engine)?;
                } else {
                    let peers: Vec<_> = self
                        .space()
                        .tabs
                        .iter()
                        .filter(|tab| {
                            !tab.split()
                                && tab.pin == Pin::None
                                && self.current() != Some(&tab.active)
                                && engine.generation(&tab.active).is_some()
                                && !engine.review_address(&tab.active)
                        })
                        .map(|t| t.active.clone())
                        .collect();
                    if peers.is_empty() {
                        return Err("Open two unpinned web pages before linking panes.".into());
                    }
                    let labels = peers
                        .iter()
                        .map(|id| MenuItem::plain(self.label(engine, id)))
                        .collect::<Vec<_>>();
                    if let Some(index) =
                        self.choose_modal(window, engine, MenuAnchor::Split, &labels)
                    {
                        self.split(engine, &peers[index])?;
                    }
                }
            }
            Command::Pane => {
                let id = self.space().peer().ok_or("No linked pane")?.to_owned();
                self.select(engine, &id)?;
            }
            Command::Divider(delta) => {
                let ratio = self.space().current().ok_or("Missing tab")?.ratio;
                self.move_divider(if delta == 0 {
                    0.5
                } else {
                    ratio + f64::from(delta) * 0.05
                })?;
            }
            Command::Select(id) => {
                if self.space().peer() == Some(id.as_str()) {
                    self.select_page(&id)?;
                } else {
                    self.select_strip_tab(&id)?;
                }
            }
            Command::DropTab(id, target) => {
                self.space_mut().apply(Action::DropTab { id, target })?;
                self.changed();
            }
            Command::Cancel => {
                self.return_panel = None;
                self.close_panel(true);
                self.focus_page();
            }
            Command::Dismiss => self.dismiss(),
            Command::Filter(value) => {
                if let Some(panel) = self.panel.as_mut() {
                    panel.query = value;
                    panel.selected = 0;
                    if panel.kind == Panel::Find {
                        self.find_step(engine, 0)?;
                    }
                }
            }
            Command::Activate(id) => self.activate(&id, window, engine)?,
            Command::Remove(id) => self.remove(&id, window, engine)?,
            Command::Edit(id) => self.edit(&id, window, engine)?,
            Command::TogglePinned => self.pinned = !self.pinned,
            Command::Primary => self.primary(engine)?,
            Command::Secondary => match self.panel.as_ref().map(|p| p.kind) {
                Some(Panel::Later | Panel::Bookmarks) => {
                    let bookmark = self
                        .panel
                        .as_ref()
                        .is_some_and(|p| p.kind == Panel::Bookmarks);
                    self.editor(Edit::Add(bookmark), String::new());
                }
                _ if self
                    .current()
                    .is_some_and(|id| engine.generation(id).is_some()) =>
                {
                    self.dispatch(Command::Close, window, engine)?
                }
                _ => self.show_panel(Panel::Palette),
            },
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_addresses_never_send_credentials_or_file_paths_to_search() {
        for text in [
            r"C:\Private\index.html",
            "https://a@localhost",
            "file:///profile",
            "javascript:alert(1)",
            "team plans",
            "../notes",
            "./file",
            "https://..",
            "example..test",
            "https://host:0/",
            "http://@host/",
        ] {
            assert!(resolve(text).is_err(), "{text}");
        }
        assert_eq!(
            resolve("127.0.0.1:8000/test").unwrap(),
            "http://127.0.0.1:8000/test"
        );
        assert_eq!(resolve("example.org").unwrap(), "https://example.org/");
    }
}
