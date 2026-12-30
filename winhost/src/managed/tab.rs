use super::Event;
use crate::engine_ffi::{Message, Page, Signal};
use crate::recovery_ffi::{Command, Keep, Key, Store};
use odin_shell::Safety;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use url::Url;

const VERIFY: &str = "JSON.stringify(window.odin ? window.odin.read() : null)";
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);
const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Deserialize)]
pub(super) struct Fixture {
    id: String,
    kind: String,
    page: String,
    role: String,
    reload_safe: bool,
    protection: Vec<String>,
    #[serde(skip)]
    intended: String,
}

impl Fixture {
    pub fn new(value: &Value, url: &str) -> Result<Self, String> {
        let mut task: Fixture = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        let port = Url::parse(url)
            .ok()
            .and_then(|u| u.port())
            .filter(|p| *p != 0)
            .ok_or("Missing fixture port")?;
        if task.page != format!("/page/{}", task.id)
            || url != format!("http://127.0.0.1:{port}{}", task.page)
        {
            return Err("Unrecognized fixture address".into());
        }
        task.intended = url.into();
        Ok(task)
    }

    fn confirms(&self, url: &str, payload: &str) -> bool {
        let Ok(state) = serde_json::from_str::<Value>(payload) else {
            return false;
        };
        url == self.intended
            && state["id"] == self.id
            && state["kind"] == self.kind
            && state["path"] == self.page
            && state["fault"] == ""
            && state["document"].as_u64().is_some_and(|n| n > 0)
            && state["origin"].as_str() == self.intended.strip_suffix(&self.page)
    }

    fn eligible(&self) -> bool {
        self.safe_get() && matches!(self.role.as_str(), "standby" | "dormant")
    }

    pub fn safe_get(&self) -> bool {
        self.reload_safe
            && self.protection.is_empty()
            && matches!(self.role.as_str(), "active" | "standby" | "dormant")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Restore {
    Live,
    Released,
    Session,
    SessionRelease,
    AddressOnly,
}

impl Restore {
    pub fn repeatable(self) -> bool {
        matches!(self, Self::Released | Self::Session | Self::SessionRelease)
    }

    pub fn release(self) -> bool {
        matches!(self, Self::Released | Self::SessionRelease)
    }
}

pub(super) enum Phase {
    Pending {
        op: &'static str,
        verification: Option<u64>,
        deadline: Instant,
    },
    Interactive {
        op: &'static str,
    },
    Ready,
    Failed(String),
    Unloaded,
}

impl Phase {
    fn start(op: &'static str) -> Self {
        Self::waiting(op, Instant::now())
    }

    fn waiting(op: &'static str, now: Instant) -> Self {
        Self::Pending {
            op,
            verification: None,
            deadline: now + NAVIGATION_TIMEOUT,
        }
    }

    fn update_input(&mut self, interactive: bool, now: Instant) -> bool {
        *self = match *self {
            Self::Pending {
                op,
                verification: None,
                ..
            } if interactive => Self::Interactive { op },
            Self::Interactive { op } if !interactive => Self::waiting(op, now),
            _ => return false,
        };
        true
    }

    pub fn label(&self) -> &'static str {
        match self {
            Phase::Pending { .. } | Phase::Interactive { .. } => "loading",
            Phase::Ready => "ready",
            Phase::Failed(_) => "failed",
            Phase::Unloaded => "unloaded",
        }
    }
}

pub(super) struct Tab {
    pub id: String,
    pub generation: u64,
    pub url: String,
    pub title: String,
    pub phase: Phase,
    pub visible: bool,
    pub last_interaction: u64,
    pub fixture: Option<Fixture>,
    pub confirmed: bool,
    pub restore: Restore,
    pub keep: Keep,
    pub split: bool,
    pub page: Option<Page>,
    retry_url: Option<String>,
    restored_title: Option<String>,
    next_request: u64,
    scripts: BTreeMap<u64, (u64, Instant)>,
}

impl Tab {
    pub fn new(id: &str, url: &str, fixture: Option<Fixture>, page: Page) -> Self {
        let retry_url = (fixture.as_ref().is_none_or(Fixture::safe_get) && url != "about:blank")
            .then(|| url.to_owned());
        Self {
            id: id.into(),
            generation: 1,
            url: url.into(),
            title: String::new(),
            phase: Phase::start("open"),
            visible: false,
            last_interaction: 0,
            fixture,
            confirmed: false,
            restore: Restore::Live,
            keep: Keep::Automatic,
            split: false,
            page: Some(page),
            retry_url,
            restored_title: None,
            next_request: 0,
            scripts: BTreeMap::new(),
        }
    }

    pub fn saved(
        record: crate::recovery_ffi::Record,
        fixture: Option<Fixture>,
        keep: Keep,
        restore: Restore,
    ) -> Self {
        Self {
            id: record.key.tab,
            generation: record.generation,
            url: record.url,
            title: record.title,
            phase: if restore == Restore::AddressOnly {
                Phase::Failed("Odin kept the address. The previous request and any form text cannot be restored.".into())
            } else {
                Phase::Unloaded
            },
            visible: false,
            last_interaction: 0,
            fixture,
            confirmed: false,
            restore,
            keep,
            split: false,
            page: None,
            retry_url: None,
            restored_title: None,
            next_request: 0,
            scripts: BTreeMap::new(),
        }
    }

    pub fn next_generation(&self) -> Result<u64, String> {
        self.generation
            .checked_add(1)
            .ok_or_else(|| "No further navigation generation".into())
    }

    pub fn begin(&mut self, op: &'static str) {
        self.phase = Phase::start(op);
        self.confirmed = false;
        self.restored_title = None;
    }

    pub fn page_mut(&mut self) -> Result<&mut Page, String> {
        self.page
            .as_mut()
            .ok_or_else(|| "Page is not loaded".into())
    }

    pub fn ready(&self) -> bool {
        matches!(self.phase, Phase::Ready) && self.page.as_ref().is_some_and(Page::ready)
    }

    pub fn interactive(&self) -> bool {
        self.restore == Restore::Live
            && matches!(
                self.phase,
                Phase::Ready
                    | Phase::Interactive { .. }
                    | Phase::Pending {
                        verification: None,
                        ..
                    }
            )
            && self.page.as_ref().is_some_and(Page::interactive)
    }

    pub fn verified(&self) -> bool {
        self.confirmed
            && self.ready()
            && self
                .fixture
                .as_ref()
                .is_some_and(|f| f.intended == self.url)
    }

    pub fn read_identity(&self) -> Option<String> {
        if self.fixture.is_some()
            || !self.ready()
            || self.restore != Restore::Live
            || !self.scripts.is_empty()
        {
            return None;
        }
        self.page.as_ref()?.read_identity(&self.url)
    }

    pub fn set_retry_url(&mut self, url: Option<String>) {
        self.retry_url = url;
    }

    pub fn can_retry_ordinary(&self) -> bool {
        self.restore == Restore::Live
            && matches!(self.phase, Phase::Failed(_))
            && !self.page.as_ref().is_some_and(Page::edited)
            && self.fixture.as_ref().is_none_or(Fixture::safe_get)
            && self
                .retry_url
                .as_deref()
                .is_some_and(|url| url == self.url && url != "about:blank")
    }

    pub fn safety(&self, classified: bool) -> Safety {
        let fixture_get = self.verified() && self.fixture.as_ref().is_some_and(Fixture::safe_get);
        let observed_get = self.page.as_ref().is_some_and(|p| p.restartable(&self.url));
        Safety {
            ready: self.ready(),
            protected: self.restore == Restore::AddressOnly
                || self.page.as_ref().is_some_and(Page::edited)
                || self.fixture.as_ref().is_some_and(|f| !f.safe_get()),
            pending_get: self.restore.repeatable(),
            confirmed_get: observed_get && (!classified || fixture_get),
            automatic: self.keep == Keep::Automatic,
            split: self.split,
            link_only: (!fixture_get && self.read_identity().is_none()) || !observed_get,
            ..Safety::default()
        }
    }

    pub fn release_candidate(&self, now_ms: u64) -> Option<Value> {
        let page = self.page.as_ref()?;
        if self.visible
            || self.restore != Restore::Live
            || self.keep != Keep::Automatic
            || self.split
            || !self.scripts.is_empty()
            || !page.can_unload()
            || !page.restartable(&self.url)
            || page.script_errors() != 0
        {
            return None;
        }
        let identity = self.read_identity();
        let activity = match &self.fixture {
            Some(f) if self.verified() && f.eligible() => f.role.as_str(),
            None if identity.is_some() => {
                if now_ms.saturating_sub(self.last_interaction) >= 600_000 {
                    "dormant"
                } else {
                    "standby"
                }
            }
            _ => return None,
        };
        Some(json!({
            "key":Key::test(&self.id), "generation":self.generation, "url":self.url,
            "title":self.title, "visible":self.visible, "activity":activity,
            "protection":[],"load":self.phase.label(),"navigation":"get","readIdentity":identity,
            "lastInteractionMs":self.last_interaction, "keep":self.keep
        }))
    }

    fn send_script(&mut self, script: &str) -> Result<u64, String> {
        self.next_request = self
            .next_request
            .checked_add(1)
            .ok_or("Script counter exhausted")?;
        let ticket = self.next_request;
        self.page_mut()?.evaluate(ticket, script)?;
        Ok(ticket)
    }

    pub fn evaluate(&mut self, request: u64, script: &str) -> Result<(), String> {
        if !self.ready() {
            return Err("No ready document for this request.".into());
        }
        let ticket = self.send_script(script)?;
        self.scripts
            .insert(ticket, (request, Instant::now() + SCRIPT_TIMEOUT));
        Ok(())
    }

    pub fn cancel_scripts(&mut self, events: &mut Vec<Event>) {
        for (_, (request, _)) in std::mem::take(&mut self.scripts) {
            events.push(Event::Evaluated {
                id: self.id.clone(),
                request,
                result: Err("Page changed or closed.".into()),
            });
        }
    }

    fn finish(
        &mut self,
        result: Result<(), String>,
        store: &Store,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        let (op, from_ready) = match self.phase {
            Phase::Pending { op, .. } | Phase::Interactive { op } => (op, false),
            Phase::Ready if result.is_err() => ("navigate", true),
            _ => return Ok(()),
        };
        let result = if self.restore.repeatable() {
            result.and_then(|()| {
                if (self.fixture.is_some() && !self.confirmed)
                    || !self.page.as_ref().is_some_and(|p| p.restartable(&self.url))
                {
                    return Err(
                        "Could not verify restored document. Recovery entry retained.".into(),
                    );
                }
                if self.restore.release() {
                    let identity = if self.fixture.is_none() {
                        self.page.as_ref().and_then(|p| p.read_identity(&self.url))
                    } else {
                        None
                    };
                    if !self.confirmed && identity.is_none() {
                        return Err("No independent confirmation for the saved page".into());
                    }
                    store.confirm(
                        &Command::restore(&self.id, self.generation, &self.url),
                        &self.url,
                        identity,
                    )?;
                }
                if let Some(title) = self.restored_title.take().filter(|value| !value.is_empty()) {
                    self.title = title;
                }
                self.restore = Restore::Live;
                Ok(())
            })
        } else {
            result
        };
        self.phase = match &result {
            Ok(()) => {
                if !self.page.as_ref().is_some_and(|p| p.restartable(&self.url))
                    || self.fixture.as_ref().is_some_and(|f| !f.safe_get())
                {
                    self.retry_url = None;
                } else {
                    self.retry_url = (self.url != "about:blank").then(|| self.url.clone());
                }
                Phase::Ready
            }
            Err(error) => {
                self.confirmed = false;
                if from_ready {
                    self.retry_url = None;
                }
                self.cancel_scripts(events);
                if self.restore.release() {
                    store.cancel(&self.id)?;
                }
                Phase::Failed(error.clone())
            }
        };
        events.push(Event::Completed {
            id: self.id.clone(),
            op: op.into(),
            result,
        });
        Ok(())
    }

    fn message(
        &mut self,
        message: Message,
        store: &Store,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        if message.generation != self.generation
            || matches!(self.phase, Phase::Failed(_) | Phase::Unloaded)
        {
            return Ok(());
        }
        match message.signal {
            Signal::Script(ticket, result) => {
                if matches!(self.phase, Phase::Pending { verification: Some(expected), .. } if expected == ticket)
                {
                    self.confirmed = self.page.as_ref().is_some_and(Page::ready)
                        && self
                            .fixture
                            .as_ref()
                            .is_some_and(|f| result.is_ok_and(|s| f.confirms(&self.url, &s)));
                    self.finish(Ok(()), store, events)?;
                } else if let Some((request, _)) = self.scripts.remove(&ticket) {
                    events.push(Event::Evaluated {
                        id: self.id.clone(),
                        request,
                        result,
                    });
                }
            }
            Signal::Failed(reason) => self.finish(Err(reason), store, events)?,
            Signal::Updated | Signal::Loaded => {
                if !self.page.as_ref().is_some_and(Page::ready) {
                    self.confirmed = false;
                }
                if let Some(url) = &message.url {
                    if url != &self.url {
                        self.confirmed = false;
                        if self.retry_url.as_deref() != Some(url.as_str()) {
                            self.retry_url = None;
                        }
                    }
                    if self.restore == Restore::Live {
                        self.url.clone_from(url);
                    }
                }
                if self.restore.repeatable()
                    && matches!(message.signal, Signal::Loaded)
                    && message.url.as_deref() != Some(&self.url)
                {
                    return self.finish(
                        Err("Restored page redirected. Keep the recovery record.".into()),
                        store,
                        events,
                    );
                }
                if let Some(title) = message.title {
                    if self.restore == Restore::Live {
                        self.title = title;
                    } else if message.url.as_ref() == Some(&self.url) {
                        self.restored_title = Some(title);
                    }
                }
                if matches!(message.signal, Signal::Updated) || matches!(self.phase, Phase::Ready) {
                    events.push(Event::Updated {
                        id: self.id.clone(),
                    });
                } else if let Phase::Pending {
                    op,
                    verification: None,
                    ..
                }
                | Phase::Interactive { op } = self.phase
                {
                    if self
                        .fixture
                        .as_ref()
                        .is_some_and(|f| message.url.as_ref() == Some(&f.intended))
                    {
                        if let Ok(ticket) = self.send_script(VERIFY) {
                            self.phase = Phase::Pending {
                                op,
                                verification: Some(ticket),
                                deadline: Instant::now() + SCRIPT_TIMEOUT,
                            };
                            return Ok(());
                        }
                    }
                    self.finish(Ok(()), store, events)?;
                }
            }
        }
        Ok(())
    }

    pub fn poll(&mut self, store: &Store, events: &mut Vec<Event>) -> Result<(), String> {
        if self.page.is_none() {
            return Ok(());
        }
        while let Some(message) = self.page_mut()?.poll()? {
            self.message(message, store, events)?;
        }
        let now = Instant::now();
        if matches!(
            self.phase,
            Phase::Pending { .. } | Phase::Interactive { .. }
        ) && self.phase.update_input(self.interactive(), now)
        {
            events.push(Event::Updated {
                id: self.id.clone(),
            });
        }
        if matches!(self.phase, Phase::Pending { deadline, .. } if deadline <= now) {
            self.finish(
                Err("Navigation timed out. Retry in Servo.".into()),
                store,
                events,
            )?;
        }
        self.scripts.retain(|_, (request, deadline)| {
            if *deadline > now {
                return true;
            }
            events.push(Event::Evaluated {
                id: self.id.clone(),
                request: *request,
                result: Err("JavaScript timed out.".into()),
            });
            false
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PAGE: &str = "http://127.0.0.1:8080/page/t19";

    fn task() -> Value {
        json!({
            "id":"t19","kind":"journal","page":"/page/t19","role":"dormant",
            "reload_safe":true,"protection":[]
        })
    }

    #[test]
    fn interactive_load_never_confirms_and_replacement_gets_one_fresh_deadline() {
        let now = Instant::now();
        let mut phase = Phase::waiting("open", now);
        assert!(phase.update_input(true, now));
        assert!(matches!(phase, Phase::Interactive { op: "open" }));
        let later = now + NAVIGATION_TIMEOUT * 2;
        assert!(!phase.update_input(true, later));
        assert_eq!(phase.label(), "loading");
        assert!(phase.update_input(false, later));
        let end = later + NAVIGATION_TIMEOUT;
        assert!(!phase.update_input(false, end));
        assert!(matches!(
            phase,
            Phase::Pending { op: "open", deadline, verification: None } if deadline == end
        ));
    }

    #[test]
    fn input_cannot_extend_verification_or_reactivate_failure() {
        let now = Instant::now();
        let mut phase = Phase::Pending {
            op: "restore",
            verification: Some(1),
            deadline: now,
        };
        assert!(!phase.update_input(true, now));
        assert!(matches!(
            phase,
            Phase::Pending { verification: Some(1), deadline, .. } if deadline == now
        ));
        let mut failed = Phase::Failed("expired".into());
        assert!(!failed.update_input(true, now));
        assert_eq!(failed.label(), "failed");
    }

    #[test]
    fn trust_requires_the_literal_declared_fixture_address() {
        for url in [
            "https://127.0.0.1:8080/page/t19",
            "http://localhost:8080/page/t19",
            "http://user@127.0.0.1:8080/page/t19",
            "http://127.0.0.1:8080/page/t20",
            "http://127.0.0.1:8080/page/t19?edited",
            "http://127.0.0.1:0/page/t19",
        ] {
            assert!(Fixture::new(&task(), url).is_err(), "{url}");
        }
    }

    #[test]
    fn document_verification_matches_origin_identity_and_fault_state() {
        let fixture = Fixture::new(&task(), PAGE).unwrap();
        let state = json!({
            "id":"t19","kind":"journal","path":"/page/t19","document":1,
            "fault":"","origin":"http://127.0.0.1:8080"
        });
        assert!(fixture.confirms(PAGE, &state.to_string()));
        assert!(!fixture.confirms("http://127.0.0.1:8081/page/t19", &state.to_string()));
        assert!(!fixture.confirms(PAGE, "not JSON"));
        assert!(!fixture.confirms(PAGE, "null"));
        for (key, invalid) in [
            ("id", json!("t20")),
            ("kind", json!("draft")),
            ("document", json!(0)),
            ("document", json!(true)),
            ("path", json!("/page/t19#wrong")),
            ("origin", json!("http://127.0.0.1:9999")),
            ("fault", json!("expired")),
        ] {
            let mut different = state.clone();
            different[key] = invalid;
            assert!(!fixture.confirms(PAGE, &different.to_string()), "{key}");
        }
    }

    #[test]
    fn release_requires_positive_evidence_and_no_protection() {
        assert!(Fixture::new(&task(), PAGE).unwrap().eligible());
        for (key, blocked) in [
            ("role", json!("active")),
            ("role", json!("background")),
            ("role", json!("unknown")),
            ("reload_safe", json!(false)),
            ("protection", json!(["unsaved"])),
            ("protection", json!(["uncertain"])),
        ] {
            let mut changed = task();
            changed[key] = blocked;
            assert!(!Fixture::new(&changed, PAGE).unwrap().eligible(), "{key}");
        }
    }

    #[test]
    fn ordinary_retry_requires_live_failed_safe_get_matching_url() {
        let safe = Fixture::new(&task(), PAGE).unwrap();
        let mut protected_task = task();
        protected_task["reload_safe"] = json!(false);
        let protected = Fixture::new(&protected_task, PAGE).unwrap();
        let record = || crate::recovery_ffi::Record {
            key: Key::test("t19"),
            generation: 2,
            url: PAGE.into(),
            title: "Saved".into(),
            read_identity: None,
        };

        let mut tab = Tab::saved(record(), Some(safe.clone()), Keep::Automatic, Restore::Live);
        tab.phase = Phase::Failed("HTTP 503".into());
        assert!(!tab.can_retry_ordinary());

        tab.set_retry_url(Some(PAGE.into()));
        assert!(tab.can_retry_ordinary());

        tab.url = "http://127.0.0.1:8080/page/other".into();
        assert!(!tab.can_retry_ordinary());

        tab.url = PAGE.into();
        tab.phase = Phase::Ready;
        assert!(!tab.can_retry_ordinary());

        tab.phase = Phase::Failed("HTTP 503".into());
        tab.fixture = Some(protected);
        assert!(!tab.can_retry_ordinary());

        for restore in [Restore::AddressOnly, Restore::Session, Restore::Released] {
            let mut saved = Tab::saved(record(), Some(safe.clone()), Keep::Automatic, restore);
            saved.phase = Phase::Failed("HTTP 503".into());
            saved.set_retry_url(Some(PAGE.into()));
            assert!(!saved.can_retry_ordinary());
        }
    }
}
