use super::Event;
use crate::engine_ffi::{Message, Page, Signal};
use crate::recovery_ffi::{Command, Key, Store};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use url::Url;

const VERIFY: &str = "JSON.stringify(window.odin ? window.odin.read() : null)";
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);
const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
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
        self.reload_safe
            && self.protection.is_empty()
            && matches!(self.role.as_str(), "standby" | "dormant")
    }
}

pub(super) enum Phase {
    Pending {
        op: &'static str,
        verification: Option<u64>,
        deadline: Instant,
    },
    Ready,
    Failed(String),
    Unloaded,
}

impl Phase {
    fn start(op: &'static str) -> Self {
        Self::Pending {
            op,
            verification: None,
            deadline: Instant::now() + NAVIGATION_TIMEOUT,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Phase::Pending { .. } => "loading",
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
    pub saved: bool,
    pub page: Option<Page>,
    next_request: u64,
    scripts: BTreeMap<u64, (u64, Instant)>,
}

impl Tab {
    pub fn new(id: &str, url: &str, fixture: Option<Fixture>, page: Page) -> Self {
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
            saved: false,
            page: Some(page),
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
    }

    pub fn page_mut(&mut self) -> Result<&mut Page, String> {
        self.page
            .as_mut()
            .ok_or_else(|| "Page is not loaded".into())
    }

    pub fn ready(&self) -> bool {
        matches!(self.phase, Phase::Ready) && self.page.as_ref().is_some_and(Page::ready)
    }

    pub fn verified(&self) -> bool {
        self.confirmed
            && self.ready()
            && self
                .fixture
                .as_ref()
                .is_some_and(|f| f.intended == self.url)
    }

    pub fn release_candidate(&self) -> Option<Value> {
        let fixture = self.fixture.as_ref()?;
        let page = self.page.as_ref()?;
        if self.visible
            || self.saved
            || !self.scripts.is_empty()
            || !self.verified()
            || !fixture.eligible()
            || !page.can_unload()
            || !page.restartable(&self.url)
            || page.script_errors() != 0
        {
            return None;
        }
        Some(json!({
            "key":Key::test(&self.id), "generation":self.generation, "url":self.url,
            "title":self.title, "visible":self.visible, "activity":fixture.role,
            "protection":fixture.protection,"load":self.phase.label(),"navigation":"get",
            "lastInteractionMs":self.last_interaction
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
        let op = match self.phase {
            Phase::Pending { op, .. } => op,
            Phase::Ready if result.is_err() => "navigate",
            _ => return Ok(()),
        };
        let result = if self.saved {
            result.and_then(|()| {
                if !self.confirmed {
                    return Err(
                        "Could not verify restored document. Recovery entry retained.".into(),
                    );
                }
                store.confirm(
                    &Command::restore(&self.id, self.generation, &self.url),
                    &self.url,
                )?;
                self.saved = false;
                Ok(())
            })
        } else {
            result
        };
        self.phase = match &result {
            Ok(()) => Phase::Ready,
            Err(error) => {
                self.confirmed = false;
                self.cancel_scripts(events);
                if self.saved {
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
                    }
                    if !self.saved {
                        self.url.clone_from(url);
                    }
                }
                if !self.saved
                    || (matches!(message.signal, Signal::Loaded)
                        && message.url.as_deref() == Some(&self.url))
                {
                    if let Some(title) = message.title {
                        self.title = title;
                    }
                }
                if matches!(message.signal, Signal::Updated) {
                    events.push(Event::Updated {
                        id: self.id.clone(),
                    });
                } else if matches!(
                    self.phase,
                    Phase::Pending {
                        verification: None,
                        ..
                    }
                ) {
                    if self
                        .fixture
                        .as_ref()
                        .is_some_and(|f| message.url.as_ref() == Some(&f.intended))
                    {
                        if let Ok(ticket) = self.send_script(VERIFY) {
                            if let Phase::Pending {
                                verification,
                                deadline,
                                ..
                            } = &mut self.phase
                            {
                                *verification = Some(ticket);
                                *deadline = Instant::now() + SCRIPT_TIMEOUT;
                            }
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
}
