use super::tab::{Fixture, Restore, Tab};
use super::{address, Managed};
use crate::recovery_ffi::{Command, Keep, Key, Record, Restart};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTab {
    pub id: String,
    pub keep: String,
    pub pinned: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct SessionPlan {
    pub selected: Option<String>,
    pub pages: Vec<SessionTab>,
    pub workspace: Option<odin_shell::Desktop>,
}

pub(super) struct Scope {
    origin: Option<String>,
    tasks: Option<BTreeMap<String, Fixture>>,
}

impl Scope {
    fn new(origin: Option<&str>, tasks: &[Value], trusted: bool) -> Result<Self, String> {
        if let Some(origin) = origin {
            let port = Url::parse(origin)
                .ok()
                .and_then(|u| u.port())
                .filter(|p| *p > 0)
                .ok_or("Invalid session origin")?;
            if origin != format!("http://127.0.0.1:{port}") {
                return Err("Invalid session origin".into());
            }
        }
        let tasks = if trusted {
            let root = origin.ok_or("Only a loopback workflow can classify fixtures")?;
            let mut known = BTreeMap::new();
            for task in tasks {
                let url = format!(
                    "{}{}",
                    root,
                    task["page"].as_str().ok_or("Missing fixture address")?
                );
                let fixture = Fixture::new(task, &url)?;
                if known.insert(url, fixture).is_some() {
                    return Err("Duplicate fixture address".into());
                }
            }
            Some(known)
        } else {
            None
        };
        Ok(Self {
            origin: origin.map(str::to_owned),
            tasks,
        })
    }

    fn allows(&self, url: &str) -> bool {
        self.origin.as_ref().is_none_or(|root| {
            url.strip_prefix(root)
                .is_some_and(|path| path.starts_with("/page/"))
                && canonical_web(url)
        })
    }

    pub fn classify(&self, url: &str) -> Result<Option<Fixture>, String> {
        if !self.allows(url) {
            return Err("Refusing an address outside the workflow".into());
        }
        Ok(self
            .tasks
            .as_ref()
            .and_then(|tasks| tasks.get(url).cloned()))
    }

    fn replay(&self, tab: &Tab) -> bool {
        tab.safety(self.tasks.is_some()).decide().replay_get
    }
}

fn canonical_web(url: &str) -> bool {
    !url.contains('\\')
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && address(url).is_ok_and(|value| {
            matches!(value.scheme(), "http" | "https")
                && value.port() != Some(0)
                && value.as_str() == url
        })
}

struct CheckpointPayload {
    metadata: Vec<Value>,
    selection: Option<Key>,
    keep_values: Vec<(String, Keep)>,
}

struct Prepared {
    plan: SessionPlan,
    tabs: Vec<Tab>,
    starts: Vec<usize>,
}

impl Prepared {
    fn load(scope: &Scope, restart: Restart, releases: Vec<Record>) -> Result<Self, String> {
        let mut commands = BTreeMap::new();
        for command in restart.starts {
            if command.generation <= 1
                || commands.insert(command.key.tab.clone(), command).is_some()
            {
                return Err("Invalid restore reservation".into());
            }
        }
        let selected = restart.session.selected;
        let mut loaded = Self {
            plan: SessionPlan {
                selected: selected.as_ref().map(|key| key.tab.clone()),
                pages: vec![],
                workspace: restart.workspace,
            },
            tabs: vec![],
            starts: vec![],
        };
        let mut ids = BTreeSet::new();
        for page in restart.session.pages {
            let record = page.record;
            let id = &record.key.tab;
            if record.key.profile != "test"
                || id.is_empty()
                || id.contains('\0')
                || !ids.insert(id.clone())
                || record.generation == 0
                || !canonical_web(&record.url)
            {
                return Err("Unsafe session record. No pages opened.".into());
            }
            let fixture = scope.classify(&record.url)?;
            let keep = page.keep.unwrap_or_default();
            let get = page.navigation == "get";
            let release = releases
                .iter()
                .find(|r| r.key == record.key && r.url == record.url);
            if get
                && (scope.tasks.is_some() || release.is_some_and(|r| r.read_identity.is_none()))
                && !fixture.as_ref().is_some_and(Fixture::safe_get)
            {
                return Err("No trusted fixture for the saved request".into());
            }
            let auto = selected.as_ref() == Some(&record.key) || keep == Keep::Running;
            let expected =
                (get && auto).then(|| Command::restore(id, record.generation, &record.url));
            if commands.remove(id) != expected {
                return Err("Invalid restore reservation".into());
            }
            if expected.is_some() {
                loaded.starts.push(loaded.tabs.len());
            }
            let restore = if !get {
                Restore::AddressOnly
            } else if release.is_some() {
                Restore::SessionRelease
            } else {
                Restore::Session
            };
            loaded.plan.pages.push(SessionTab {
                id: id.clone(),
                keep: keep.name().into(),
                pinned: page.pinned,
            });
            loaded.tabs.push(Tab::saved(record, fixture, keep, restore));
        }
        if !commands.is_empty()
            || selected.is_some_and(|key| key.profile != "test" || !ids.contains(&key.tab))
        {
            return Err("Unknown session target".into());
        }
        Ok(loaded)
    }
}

impl Managed {
    pub fn resume(
        &mut self,
        origin: Option<&str>,
        tasks: &[Value],
        trusted: bool,
    ) -> Result<SessionPlan, String> {
        if self.session.is_some() || !self.tabs.is_empty() || !self.retired.is_empty() {
            return Err("Session requires an unused window".into());
        }
        let scope = Scope::new(origin, tasks, trusted)?;
        let releases = self.store.releases()?;
        let loaded = Prepared::load(&scope, self.store.restart()?, releases)?;
        self.tabs = loaded.tabs;
        self.session = Some(scope);
        for index in loaded.starts {
            self.dispatch_restore(index, Ok(()))?;
        }
        if let Some(id) = loaded.plan.selected.as_deref() {
            self.display_pair(id, None)?;
        }
        Ok(loaded.plan)
    }

    fn build_checkpoint(
        scope: &Scope,
        tabs: &[Tab],
        ordered: &[SessionTab],
        selected: Option<&str>,
        required: Option<(&str, u64, &str)>,
    ) -> Result<CheckpointPayload, String> {
        let mut metadata = Vec::new();
        let mut seen = BTreeSet::new();
        let mut selection = None;
        let mut keep_values = Vec::new();
        let mut matched_required = false;
        for item in ordered {
            let Some(tab) = tabs.iter().find(|tab| tab.id == item.id) else {
                continue;
            };
            if !seen.insert(tab.id.as_str()) {
                return Err("Duplicate session page".into());
            }
            let keep = Keep::parse(&item.keep)?;
            if !canonical_web(&tab.url) || !scope.allows(&tab.url) {
                continue;
            }
            if selected == Some(&tab.id) {
                selection = Some(Key::test(&tab.id));
            }
            if required == Some((tab.id.as_str(), tab.generation, tab.url.as_str())) {
                matched_required = true;
            }
            keep_values.push((item.id.clone(), keep));
            metadata.push(json!({
                "key":Key::test(&tab.id),"generation":tab.generation,
                "url":tab.url,"title":tab.title,"load":tab.phase.label(),
                "navigation":if scope.replay(tab) {"get"} else {"unknown"},
                "visible":false,"activity":"unknown","protection":[],
                "keep":keep,"pinned":item.pinned
            }));
        }
        if seen.len() != tabs.len() {
            return Err("An open web page was missing from the session checkpoint".into());
        }
        if required.is_some() && !matched_required {
            return Err("Reopened page was not included in the session checkpoint".into());
        }
        Ok(CheckpointPayload {
            metadata,
            selection,
            keep_values,
        })
    }

    fn checkpoint_inner(
        &mut self,
        ordered: &[SessionTab],
        selected: Option<&str>,
        workspace: &odin_shell::Desktop,
        required: Option<(&str, u64, &str)>,
    ) -> Result<(), String> {
        let scope = self
            .session
            .as_ref()
            .ok_or("Session persistence is disabled")?;
        let payload = Self::build_checkpoint(scope, &self.tabs, ordered, selected, required)?;
        self.store
            .checkpoint(&payload.metadata, payload.selection, workspace)?;
        for (id, keep) in payload.keep_values {
            let index = self.index(&id)?;
            self.tabs[index].keep = keep;
        }
        Ok(())
    }

    pub fn checkpoint(
        &mut self,
        ordered: &[SessionTab],
        selected: Option<&str>,
        workspace: &odin_shell::Desktop,
    ) -> Result<(), String> {
        self.checkpoint_inner(ordered, selected, workspace, None)
    }

    pub fn checkpoint_reopen(
        &mut self,
        ordered: &[SessionTab],
        selected: Option<&str>,
        workspace: &odin_shell::Desktop,
        id: &str,
        generation: u64,
        url: &str,
    ) -> Result<(), String> {
        self.checkpoint_inner(ordered, selected, workspace, Some((id, generation, url)))
    }

    pub fn can_reopen(&self, id: &str) -> bool {
        self.session.as_ref().is_some_and(|scope| {
            self.find(id).is_some_and(|tab| {
                canonical_web(&tab.url)
                    && scope.allows(&tab.url)
                    && (tab.ready() || matches!(tab.phase, super::tab::Phase::Unloaded))
                    && scope.replay(tab)
            })
        })
    }

    pub fn set_keep(&mut self, id: &str, value: &str) -> Result<(), String> {
        let index = self.index(id)?;
        self.tabs[index].keep = Keep::parse(value)?;
        Ok(())
    }

    pub fn keep(&self, id: &str) -> Option<&str> {
        self.find(id).map(|tab| tab.keep.name())
    }

    pub fn set_split(&mut self, id: &str, linked: bool) -> Result<(), String> {
        let index = self.index(id)?;
        self.tabs[index].split = linked;
        Ok(())
    }

    pub fn review_address(&self, id: &str) -> bool {
        self.find(id)
            .is_some_and(|tab| tab.restore == Restore::AddressOnly)
    }

    pub fn needs_restore(&self, id: &str) -> bool {
        self.find(id)
            .is_some_and(|tab| tab.restore != Restore::Live)
    }

    pub fn mounted(&self, id: &str) -> bool {
        self.find(id)
            .is_some_and(|tab| tab.visible && tab.page.is_some())
    }

    pub fn archive_eligible(&self, id: &str) -> bool {
        self.find(id)
            .is_some_and(|tab| tab.safety(true).decide().archive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "http://127.0.0.1:8080";

    fn page(id: &str, nav: &str, keep: &str) -> Value {
        json!({
            "record":{"key":Key::test(id),"generation":7,
                      "url":format!("{ROOT}/page/{id}"),"title":format!("Saved {id}")},
            "navigation":nav,"keep":keep,"pinned":id=="selected"
        })
    }

    fn command(id: &str) -> Command {
        Command::restore(id, 7, &format!("{ROOT}/page/{id}"))
    }

    fn restart() -> Value {
        json!({
            "session":{
                "pages":[
                    page("selected","get","automatic"),
                    page("form","form","keepRunning"),
                    page("draft","unknown","keepRunning"),
                    page("lazy","get","keepLoaded"),
                    page("always","get","keepRunning")
                ],
                "selected": Key::test("selected")
            },
            "starts":[command("selected"), command("always")]
        })
    }

    fn prepare(value: Value) -> Result<Prepared, String> {
        let scope = Scope::new(Some(ROOT), &[], false)?;
        Prepared::load(&scope, serde_json::from_value(value).unwrap(), vec![])
    }

    #[test]
    fn only_selected_and_keep_running_gets_have_start_reservations() {
        let loaded = prepare(restart()).unwrap();
        assert_eq!(loaded.plan.selected.as_deref(), Some("selected"));
        assert_eq!(loaded.starts, [0, 4]);
        assert!(loaded.plan.pages[0].pinned);
        assert_eq!(loaded.plan.pages[3].keep, "keep_loaded");
        assert_eq!(loaded.plan.pages[4].keep, "keep_running");
        assert!(loaded.tabs.iter().all(|tab| tab.page.is_none()));
        for index in [1, 2] {
            let tab = &loaded.tabs[index];
            assert_eq!(tab.restore, Restore::AddressOnly);
            assert_eq!(tab.phase.label(), "failed");
            assert!(!tab.safety(false).decide().replay_get);
        }
        let lazy = &loaded.tabs[3];
        assert_eq!(lazy.phase.label(), "unloaded");
        assert_eq!(lazy.title, "Saved lazy");
        assert_eq!(lazy.generation, 7);
        assert!(lazy.safety(false).decide().replay_get);
        assert!(!lazy.safety(false).decide().archive);
    }

    #[test]
    fn pressure_restores_require_proof_and_preserve_session_selection() {
        let scope = Scope::new(Some(ROOT), &[], false).unwrap();
        let prepare_release = |proof: Option<&str>| {
            let mut release = page("lazy", "get", "automatic")["record"].clone();
            release["readIdentity"] = json!(proof);
            release["generation"] = json!(6);
            Prepared::load(
                &scope,
                serde_json::from_value(restart()).unwrap(),
                vec![serde_json::from_value(release).unwrap()],
            )
        };
        assert!(prepare_release(None).is_err());
        let prepared = prepare_release(Some("000000000000abcd")).unwrap();
        assert_eq!(prepared.starts, [0, 4]);
        assert_eq!(prepared.tabs[3].restore, Restore::SessionRelease);
        assert_eq!(prepared.tabs[3].phase.label(), "unloaded");
        assert_eq!(prepared.tabs[3].generation, 7);
        assert_eq!(prepared.plan.selected.as_deref(), Some("selected"));
    }

    #[test]
    fn refuse_a_forged_missing_or_duplicate_reservation_before_any_dispatch() {
        for (pointer, replacement) in [
            ("/starts/0/generation", json!(6)),
            ("/starts/0/url", json!(format!("{ROOT}/page/other"))),
            ("/starts/0/key/profile", json!("private")),
            ("/starts/0/kind", json!("navigate")),
            ("/starts/1", json!(command("selected"))),
            ("/starts/1", json!(command("lazy"))),
            ("/starts/1", json!(command("form"))),
            ("/starts", json!([command("selected")])),
            ("/session/pages/4/record/key/tab", json!("draft")),
            ("/session/pages/4/record/generation", json!(0)),
            ("/session/pages/4/navigation", json!("form")),
            ("/session/selected/tab", json!("missing")),
        ] {
            let mut value = restart();
            *value.pointer_mut(pointer).unwrap() = replacement;
            assert!(prepare(value).is_err(), "{pointer}");
        }
    }

    #[test]
    fn validate_the_entire_scope_including_deferred_and_address_only_pages() {
        for url in [
            "file:///notes",
            "javascript:alert(1)",
            "http://user@127.0.0.1:8080/page/lazy",
            "http://127.0.0.1:8080/page/../other",
            "http://127.0.0.1:8081/page/lazy",
            "http://127.0.0.1:8080/page/lazy\n",
            "http://127.0.0.1:8080/other",
        ] {
            let mut value = restart();
            value["session"]["pages"][3]["record"]["url"] = json!(url);
            assert!(prepare(value).is_err(), "{url}");
        }
        assert!(Scope::new(None, &[], true).is_err());
        assert!(Scope::new(Some("http://localhost:8080"), &[], true).is_err());
    }

    #[test]
    fn workflow_trust_requires_a_safe_manifest_page_even_with_a_matching_start() {
        let value = json!({
            "session":{"selected": Key::test("selected"),"pages":[page("selected","get","automatic")]},
            "starts":[command("selected")]
        });
        let task = json!({
            "id":"selected","kind":"journal","page":"/page/selected","role":"dormant",
            "reload_safe":true,"protection":[]
        });
        let check = |tasks: &[Value], trusted| {
            let scope = Scope::new(Some(ROOT), tasks, trusted).unwrap();
            Prepared::load(
                &scope,
                serde_json::from_value(value.clone()).unwrap(),
                vec![],
            )
        };
        assert!(check(&[], true).is_err());
        assert!(check(std::slice::from_ref(&task), true).unwrap().tabs[0]
            .fixture
            .is_some());
        assert!(check(std::slice::from_ref(&task), false).unwrap().tabs[0]
            .fixture
            .is_none());
        for (key, bad) in [
            ("protection", json!(["media"])),
            ("role", json!("background")),
            ("reload_safe", json!(false)),
        ] {
            let mut protected = task.clone();
            protected[key] = bad;
            assert!(check(&[protected], true).is_err(), "{key}");
        }
    }

    #[test]
    fn reopen_checkpoint_requires_exact_tab_generation_and_url_in_metadata() {
        let scope = Scope::new(Some(ROOT), &[], false).unwrap();
        let url = format!("{ROOT}/page/reopened");
        let record = Record {
            key: Key::test("reopened"),
            generation: 3,
            url: url.clone(),
            title: "Reopened".into(),
            read_identity: None,
        };
        let tabs = vec![Tab::saved(record, None, Keep::Automatic, Restore::Live)];
        let ordered = vec![SessionTab {
            id: "reopened".into(),
            keep: "automatic".into(),
            pinned: false,
        }];
        let payload = Managed::build_checkpoint(
            &scope,
            &tabs,
            &ordered,
            Some("reopened"),
            Some(("reopened", 3, &url)),
        )
        .unwrap();
        assert_eq!(payload.selection, Some(Key::test("reopened")));
        assert_eq!(payload.metadata.len(), 1);
        assert_eq!(payload.metadata[0]["key"], json!(Key::test("reopened")));
        assert_eq!(payload.metadata[0]["generation"], json!(3));
        assert_eq!(payload.metadata[0]["url"], json!(url));
        assert!(Managed::build_checkpoint(
            &scope,
            &tabs,
            &ordered,
            Some("reopened"),
            Some(("reopened", 4, &url)),
        )
        .is_err());
        assert!(Managed::build_checkpoint(
            &scope,
            &tabs,
            &ordered,
            Some("reopened"),
            Some(("other", 3, &url)),
        )
        .is_err());
        assert!(Managed::build_checkpoint(
            &scope,
            &tabs,
            &ordered,
            Some("reopened"),
            Some(("reopened", 3, &format!("{ROOT}/page/other"))),
        )
        .is_err());
    }
}
