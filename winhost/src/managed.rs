mod session;
mod tab;

use crate::engine_ffi::{Engine, Page};
use crate::recovery_ffi::{Command, Key, Store};
use serde_json::{json, Value};
use session::Scope;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;
use tab::{Fixture, Phase, Restore, Tab};
use url::Url;

pub use crate::engine_ffi::{Frame, Pointer, Viewport};
pub use session::{SessionPlan, SessionTab};

#[derive(Debug)]
pub enum Event {
    Completed {
        id: String,
        op: String,
        result: Result<(), String>,
    },
    Evaluated {
        id: String,
        request: u64,
        result: Result<String, String>,
    },
    Updated {
        id: String,
    },
}

pub struct Managed {
    engine: Rc<Engine>,
    store: Store,
    automatic: bool,
    viewport: Viewport,
    start: Instant,
    tabs: Vec<Tab>,
    retired: BTreeSet<String>,
    selected: Option<String>,
    pending: Vec<Event>,
    session: Option<Scope>,
    fault: Option<String>,
}

fn address(value: &str) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|e| format!("Invalid URL: {e}"))?;
    if !value.contains('\0')
        && (value == "about:blank"
            || (matches!(url.scheme(), "http" | "https")
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()))
    {
        Ok(url)
    } else {
        Err("Use an HTTP(S) address without embedded credentials or about:blank".into())
    }
}

impl Managed {
    pub fn new(
        engine_dll: &Path,
        recovery_dll: &Path,
        profile: &Path,
        automatic: bool,
        wake: extern "C" fn(),
        viewport: Viewport,
    ) -> Result<Self, String> {
        let store = Store::new(recovery_dll, &profile.join("recovery"), automatic)?;
        let engine = Engine::new(engine_dll, wake)?;
        Ok(Self {
            engine,
            store,
            automatic,
            viewport,
            start: Instant::now(),
            tabs: vec![],
            retired: BTreeSet::new(),
            selected: None,
            pending: vec![],
            session: None,
            fault: None,
        })
    }

    fn find(&self, id: &str) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        self.tabs
            .iter()
            .position(|tab| tab.id == id)
            .ok_or_else(|| "Unknown tab".into())
    }

    pub fn ids(&self) -> Vec<String> {
        self.tabs.iter().map(|tab| tab.id.clone()).collect()
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn visible(&self, id: &str) -> bool {
        self.find(id).is_some_and(|t| t.visible)
    }

    pub fn ready(&self, id: &str) -> bool {
        self.find(id).is_some_and(Tab::ready)
    }

    pub fn interactive(&self, id: &str) -> bool {
        self.find(id).is_some_and(Tab::interactive)
    }

    pub fn verified(&self, id: &str) -> bool {
        self.find(id).is_some_and(Tab::verified)
    }

    pub fn read_identity(&self, id: &str) -> Option<String> {
        self.find(id).and_then(Tab::read_identity)
    }

    pub fn has_saved_restore(&self, id: &str) -> bool {
        self.find(id).is_some_and(|t| t.restore.repeatable())
    }

    pub fn edited(&self, id: &str) -> bool {
        self.find(id)
            .and_then(|t| t.page.as_ref())
            .is_some_and(Page::edited)
    }

    pub fn any_edited(&self) -> bool {
        self.tabs
            .iter()
            .filter_map(|t| t.page.as_ref())
            .any(Page::edited)
    }

    pub fn restartable(&self, id: &str) -> bool {
        self.find(id)
            .is_some_and(|t| t.ready() && t.page.as_ref().is_some_and(|p| p.restartable(&t.url)))
    }

    pub fn can_retry_ordinary(&self, id: &str) -> bool {
        self.find(id).is_some_and(Tab::can_retry_ordinary)
    }

    pub fn retry_ordinary(&mut self, id: &str) -> Result<(), String> {
        let index = self.index(id)?;
        let tab = &self.tabs[index];
        if tab.restore != Restore::Live {
            return Err("Keep this saved address. Open a fresh tab for a new request.".into());
        }
        if !matches!(tab.phase, Phase::Failed(_)) {
            return Err("No failed page to retry".into());
        }
        if tab.page.as_ref().is_some_and(Page::edited) {
            return Err("Retry paused to protect unsaved edits in this tab.".into());
        }
        if !tab.can_retry_ordinary() {
            return Err(
                "Cannot safely retry this request automatically. Review the address to open a fresh page."
                    .into(),
            );
        }
        let url = tab.url.clone();
        self.navigate(id, "navigate", Some(&url))
    }

    pub fn generation(&self, id: &str) -> Option<u64> {
        self.find(id).map(|t| t.generation)
    }

    pub fn surface(&self, id: &str) -> Option<u64> {
        self.find(id)
            .and_then(|t| t.page.as_ref())
            .map(Page::surface)
    }

    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.viewport = viewport;
    }

    pub fn url(&self, id: &str) -> Option<&str> {
        self.find(id).map(|t| t.url.as_str())
    }

    pub fn title(&self, id: &str) -> Option<&str> {
        self.find(id).map(|t| t.title.as_str())
    }

    pub fn load(&self, id: &str) -> Option<&str> {
        self.find(id).map(|tab| match tab.phase {
            Phase::Interactive { .. } => "interactive",
            _ => tab.phase.label(),
        })
    }

    pub fn failure(&self, id: &str) -> Option<&str> {
        match &self.find(id)?.phase {
            Phase::Failed(message) => Some(message),
            _ => None,
        }
    }

    pub fn inventory(&self) -> Value {
        let mut tabs: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| t.page.is_some() || t.restore == Restore::Released)
            .collect();
        tabs.sort_unstable_by_key(|t| &t.id);
        Value::Array(
            tabs.into_iter()
                .map(|t| {
                    json!({
                        "id":t.id,"url":t.url,"load":t.phase.label(),"visible":t.visible
                    })
                })
                .collect(),
        )
    }

    pub fn open(&mut self, id: &str, url: &str, fixture: Option<&Value>) -> Result<(), String> {
        self.open_background(id, url, fixture)?;
        if let Err(error) = self.select(id) {
            self.tabs.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn open_background(
        &mut self,
        id: &str,
        url: &str,
        fixture: Option<&Value>,
    ) -> Result<(), String> {
        if id.is_empty()
            || id.contains('\0')
            || self.find(id).is_some()
            || self.retired.contains(id)
        {
            return Err("Invalid or retired page key".into());
        }
        address(url)?;
        let fixture = match &self.session {
            Some(scope) => scope.classify(url)?,
            None => fixture.map(|f| Fixture::new(f, url)).transpose()?,
        };
        let page = self.engine.open(1, url, false, self.viewport)?;
        let mut tab = Tab::new(id, url, fixture, page);
        tab.last_interaction = self.start.elapsed().as_millis() as u64;
        self.tabs.push(tab);
        Ok(())
    }

    pub fn navigate(&mut self, id: &str, op: &str, url: Option<&str>) -> Result<(), String> {
        let index = self.index(id)?;
        let tab = &mut self.tabs[index];
        if self.session.is_some() && tab.restore != Restore::Live {
            return Err("Keep this saved address. Open a fresh tab for a new request.".into());
        }
        let fixture = match (&self.session, url) {
            (Some(scope), Some(url)) => scope.classify(url)?,
            _ => None,
        };
        let (kind, action) = match (op, url) {
            ("navigate", Some(value)) => {
                address(value)?;
                ("navigate", 1)
            }
            ("back", None) => ("back", 2),
            ("forward", None) => ("forward", 3),
            ("reload", None) => ("reload", 4),
            _ => return Err("Invalid navigation command".into()),
        };
        let next_retry_url = match (op, url) {
            ("navigate", Some(value)) => (fixture.as_ref().is_none_or(Fixture::safe_get)
                && value != "about:blank")
                .then(|| value.to_owned()),
            ("reload", None) => (tab.ready()
                && tab.page.as_ref().is_some_and(|p| p.restartable(&tab.url))
                && tab.fixture.as_ref().is_none_or(Fixture::safe_get)
                && tab.url != "about:blank")
                .then(|| tab.url.clone()),
            _ => None,
        };
        let generation = tab.next_generation()?;
        if !tab.ready() {
            let target = url.ok_or("Wait for the current document before using history")?;
            let viewport = tab.page.as_ref().map_or(self.viewport, Page::viewport);
            let mut replacement = self.engine.open(generation, target, false, viewport)?;
            let selected = self.selected.as_deref() == Some(id);
            if tab.visible || selected {
                replacement.display(true, selected)?;
                tab.visible = true;
            }
            if tab.restore.release() {
                self.store.cancel(id)?;
            }
            tab.page = Some(replacement);
        } else {
            let result = tab
                .page_mut()?
                .navigate(generation, action, url.unwrap_or_default());
            if let Err(error) = result {
                tab.generation = generation;
                tab.cancel_scripts(&mut self.pending);
                return Err(error);
            }
        }
        tab.cancel_scripts(&mut self.pending);
        tab.generation = generation;
        tab.restore = Restore::Live;
        tab.set_retry_url(next_retry_url);
        if let Some(url) = url {
            tab.url = url.to_owned();
            tab.title.clear();
            tab.fixture = fixture;
        }
        tab.begin(kind);
        Ok(())
    }

    pub fn close(&mut self, id: &str) -> Result<(), String> {
        let index = self.index(id)?;
        if self.tabs[index].restore.release() {
            self.store.cancel(id)?;
        }
        let mut tab = self.tabs.remove(index);
        tab.cancel_scripts(&mut self.pending);
        if self.selected() == Some(id) {
            self.selected = None;
        }
        self.retired.insert(tab.id);
        Ok(())
    }

    pub fn select(&mut self, id: &str) -> Result<bool, String> {
        let index = self.index(id)?;
        let restore = matches!(self.tabs[index].phase, Phase::Unloaded);
        if restore {
            if let Err(error) = self.start_restore(index, false) {
                let _ = self.display_pair(id, None);
                return Err(error);
            }
        }
        self.display_pair(id, None)?;
        Ok(restore)
    }

    pub fn display_pair(&mut self, selected: &str, other: Option<&str>) -> Result<(), String> {
        let index = self.index(selected)?;
        if other == Some(selected) {
            return Err("A split requires two distinct pages".into());
        }
        let peer = other.map(|id| self.index(id)).transpose()?;
        if let Some(peer) = peer {
            self.tabs[index].split = true;
            self.tabs[peer].split = true;
            if matches!(self.tabs[peer].phase, Phase::Unloaded) {
                self.start_restore(peer, true)?;
            }
        }
        if matches!(self.tabs[index].phase, Phase::Unloaded) {
            self.start_restore(index, false)?;
        }
        for tab in &mut self.tabs {
            if tab.id != selected {
                let visible = other == Some(&tab.id);
                if tab.visible != visible || self.selected.as_deref() == Some(&tab.id) {
                    if let Some(page) = tab.page.as_mut() {
                        page.display(visible, false)?;
                    }
                    tab.visible = visible && tab.page.is_some();
                }
            }
        }
        let tab = &mut self.tabs[index];
        if let Some(page) = &mut tab.page {
            if !tab.visible || self.selected.as_deref() != Some(selected) {
                page.display(true, true)?;
            }
            tab.visible = true;
        } else {
            tab.visible = false;
        }
        tab.last_interaction = self.start.elapsed().as_millis() as u64;
        self.selected = Some(selected.into());
        Ok(())
    }

    pub fn hide_all(&mut self) -> Result<(), String> {
        for tab in &mut self.tabs {
            if tab.visible {
                tab.page_mut()?.display(false, false)?;
                tab.visible = false;
            }
        }
        self.selected = None;
        Ok(())
    }

    pub fn restore(&mut self, id: &str) -> Result<(), String> {
        let index = self.index(id)?;
        if !matches!(self.tabs[index].phase, Phase::Failed(_))
            || !self.tabs[index].restore.repeatable()
        {
            return Err("No failed restore to retry".into());
        }
        self.start_restore(index, false)?;
        self.display_pair(id, None)
    }

    fn start_restore(&mut self, index: usize, background: bool) -> Result<(), String> {
        let tab = &mut self.tabs[index];
        if !tab.restore.repeatable() {
            return Err("Missing recovery entry".into());
        }
        tab.generation = tab.next_generation()?;
        let command = Command::restore(&tab.id, tab.generation, &tab.url);
        let reserved = if tab.restore == Restore::Released {
            self.store.authorize(&command)
        } else {
            self.store.activate(&command, background)
        };
        self.dispatch_restore(index, reserved)
    }

    fn dispatch_restore(
        &mut self,
        index: usize,
        reserved: Result<(), String>,
    ) -> Result<(), String> {
        let tab = &mut self.tabs[index];
        let replacement = reserved.and_then(|()| {
            self.engine
                .open(tab.generation, &tab.url, true, self.viewport)
        });
        match replacement {
            Ok(page) => {
                tab.page = Some(page);
                tab.visible = false;
                tab.begin("restore");
                Ok(())
            }
            Err(error) => {
                tab.page = None;
                tab.visible = false;
                tab.phase = Phase::Failed(error.clone());
                if tab.restore.release() {
                    self.store.cancel(&tab.id)?;
                }
                if self.session.is_some() {
                    self.pending.push(Event::Completed {
                        id: tab.id.clone(),
                        op: "restore".into(),
                        result: Err(error),
                    });
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }

    pub fn pressure(&mut self, level: &str) -> Result<Option<String>, String> {
        self.pressure_except(level, |_| false)
    }

    pub fn pressure_except(
        &mut self,
        level: &str,
        protected: impl Fn(&str) -> bool,
    ) -> Result<Option<String>, String> {
        if !matches!(level, "normal" | "warning" | "critical") {
            return Err("Invalid pressure signal".into());
        }
        if !self.automatic || self.fault.is_some() || level == "normal" {
            return Ok(None);
        }
        let now = self.start.elapsed().as_millis() as u64;
        let eligible: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| !protected(&tab.id))
            .filter_map(|tab| tab.release_candidate(now))
            .collect();
        if eligible.is_empty() {
            return Ok(None);
        }
        let command = match self.store.pressure(level, &eligible) {
            Ok(Some(command)) => command,
            Ok(None) => return Ok(None),
            Err(error) => {
                self.fault = Some(error.clone());
                return Err(error);
            }
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.id == command.key.tab) else {
            let error = "Recovery store selected an unsafe release".to_owned();
            self.fault = Some(error.clone());
            return Err(error);
        };
        let tab = &mut self.tabs[index];
        if command.kind != "unload"
            || command.key != Key::test(&tab.id)
            || command.generation != tab.generation
            || command.url.is_some()
            || protected(&tab.id)
            || tab.release_candidate(now).is_none()
        {
            let error = "Recovery store selected an unsafe release".to_owned();
            self.fault = Some(error.clone());
            return Err(error);
        }
        tab.cancel_scripts(&mut self.pending);
        tab.page = None;
        tab.phase = Phase::Unloaded;
        tab.restore = Restore::Released;
        tab.confirmed = false;
        Ok(Some(tab.id.clone()))
    }

    pub fn resize(&mut self, id: &str, viewport: Viewport) -> Result<(), String> {
        let index = self.index(id)?;
        if let Some(page) = self.tabs[index].page.as_mut() {
            page.resize(viewport)?;
        }
        if self.selected() == Some(id) && self.tabs.iter().filter(|t| t.visible).count() <= 1 {
            self.viewport = viewport;
        }
        Ok(())
    }

    pub fn frame(&mut self, id: &str) -> Result<Option<Frame<'_>>, String> {
        let index = self.index(id)?;
        if !self.tabs[index].visible {
            return Err("Page is not visible".into());
        }
        self.tabs[index].page_mut()?.frame()
    }

    pub fn evaluate(&mut self, id: &str, request: u64, script: &str) -> Result<(), String> {
        let index = self.index(id)?;
        self.tabs[index].evaluate(request, script)
    }

    fn input_target(&mut self, id: &str) -> Result<&mut Page, String> {
        let index = self.index(id)?;
        if self.selected() != Some(id)
            || !self.tabs[index].visible
            || !self.tabs[index].interactive()
        {
            return Err("A visible, interactive and focused page is required.".into());
        }
        let tab = &mut self.tabs[index];
        tab.last_interaction = self.start.elapsed().as_millis() as u64;
        tab.page_mut()
    }

    pub fn pointer(&mut self, id: &str, event: Pointer) -> Result<(), String> {
        let page = self.input_target(id)?;
        let size = page.viewport();
        if event.action != 4
            && (!(0.0..size.width as f32 / size.scale).contains(&event.x)
                || !(0.0..size.height as f32 / size.scale).contains(&event.y))
        {
            return Err("Input point lies outside the page.".into());
        }
        page.pointer(event)
    }

    pub fn key(
        &mut self,
        id: &str,
        down: bool,
        key: &str,
        code: &str,
        modifiers: u32,
        repeat: bool,
    ) -> Result<(), String> {
        let watch_edits = self.session.is_some();
        let page = self.input_target(id)?;
        let edited = watch_edits && page.edited();
        page.key(down, key, code, modifiers, repeat)?;
        if watch_edits && !edited && page.edited() {
            self.pending.push(Event::Updated { id: id.into() });
        }
        Ok(())
    }

    pub fn animating(&self) -> bool {
        self.tabs
            .iter()
            .filter_map(|t| t.page.as_ref())
            .any(Page::active)
    }

    pub fn pump(&mut self) -> Result<Vec<Event>, String> {
        self.engine.pump()?;
        let mut events = std::mem::take(&mut self.pending);
        for tab in &mut self.tabs {
            tab.poll(&self.store, &mut events)?;
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_credentials_nul_and_non_web_urls_before_touching_a_page() {
        for url in [
            "",
            "https://user:pw@example.org",
            "https://x/\0y",
            "file:///a",
            "javascript:alert(1)",
        ] {
            assert!(address(url).is_err(), "{url}");
        }
        for url in [
            "about:blank",
            "https://example.org/path",
            "http://127.0.0.1:8000/page/t01",
        ] {
            assert!(address(url).is_ok(), "{url}");
        }
    }
}
