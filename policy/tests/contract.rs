use odin_policy::*;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[path = "cases/pressure.rs"]
mod pressure;
#[path = "cases/recovery.rs"]
mod recovery;
#[path = "cases/restart.rs"]
mod restart;
#[path = "cases/scheduler.rs"]
mod scheduler;

fn key(id: usize) -> PageKey {
    PageKey::new("test", format!("t{id}"))
}

fn tab(id: usize) -> Tab {
    Tab {
        key: key(id),
        generation: 1,
        url: format!("http://127.0.0.1:8000/page/{id}"),
        title: format!("Fixture {id}"),
        visible: false,
        activity: Activity::Standby,
        protection: vec![],
        load: Load::Ready,
        navigation: Navigation::Get,
        last_interaction_ms: Some(id as u64),
        keep: None,
        pinned: false,
        private: false,
        read_identity: None,
    }
}

fn record(id: usize) -> Recovery {
    Recovery::from_tab(&tab(id)).unwrap()
}

fn open(id: usize) -> PageCommand {
    PageCommand {
        kind: Kind::Open,
        key: key(id),
        generation: 1,
        url: Some(tab(id).url),
    }
}

fn event(command: &PageCommand, outcome: Outcome) -> PageEvent {
    PageEvent {
        command: command.clone(),
        outcome,
        url: command.url.clone(),
        title: None,
        detail: None,
    }
}

/// Test-only, uniquely created directory under the local checkout's ignored target.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/fixtures");
        fs::create_dir_all(&parent).unwrap();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = parent.join(format!(
            "{nonce}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn store(&self) -> Store {
        Store::open(&self.0, "test", Scope::Regular).unwrap()
    }

    fn snapshot(&self) -> PathBuf {
        let paths: Vec<_> = fs::read_dir(&self.0)
            .unwrap()
            .map(|item| item.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
            .collect();
        assert_eq!(paths.len(), 1);
        paths[0].clone()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // All fixtures are synthetic. Keep failed cases for diagnosis.
        if !std::thread::panicking() {
            for item in fs::read_dir(&self.0).unwrap() {
                fs::remove_file(item.unwrap().path()).unwrap();
            }
            fs::remove_dir(&self.0).unwrap();
        }
    }
}

#[test]
fn shared_json_round_trips_and_missing_provenance_fails_closed() {
    let examples: Value = serde_json::from_str(include_str!("../../shared/examples.json")).unwrap();
    let saved: Recovery = serde_json::from_value(examples["recovery"].clone()).unwrap();
    let command: PageCommand = serde_json::from_value(examples["command"].clone()).unwrap();
    let mut page: Tab = serde_json::from_value(examples["tab"].clone()).unwrap();
    assert_eq!(serde_json::to_value(&saved).unwrap(), examples["recovery"]);
    assert_eq!(serde_json::to_value(&command).unwrap(), examples["command"]);
    let policy = Policy::new(true);
    assert_eq!(page.navigation, Navigation::Unknown);
    assert!(!policy.can_suspend(&page));
    page.navigation = Navigation::Get;
    assert!(policy.can_suspend(&page));
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store
        .save(saved, RecordKind::Temporary, Navigation::Get)
        .unwrap();
    let restore = store.begin_restore(&page.key, &page.key, 2).unwrap();
    assert_eq!(restore, command);
    let swift_event: PageEvent = serde_json::from_value(json!({
        "command": examples["command"], "outcome": "succeeded", "url": page.url
    }))
    .unwrap();
    assert_eq!(
        store.ack(&page.key, &swift_event, true).unwrap(),
        Ack::Consumed
    );
}

#[test]
fn unknown_engine_hazards_are_never_treated_as_empty_protection() {
    let mut value = serde_json::to_value(tab(1)).unwrap();
    value["protection"] = json!(["screenSharing"]);
    let page: Tab = serde_json::from_value(value).unwrap();
    assert_eq!(page.protection, [Protection::Uncertain]);
    assert!(!Policy::new(true).can_suspend(&page));
}

#[test]
fn navigation_needs_exact_intent_and_positive_content_confirmation() {
    let mut command = open(1);
    command.kind = Kind::Restore;
    command.url = Some("https://example.test/notes?q=one%20two#end".into());
    let success = event(&command, Outcome::Succeeded);
    assert!(matches_navigation(&command, &success, true));
    assert!(!matches_navigation(&command, &success, false));
    for outcome in [
        Outcome::Started,
        Outcome::Updated,
        Outcome::Failed,
        Outcome::Unsupported,
    ] {
        assert!(!matches_navigation(
            &command,
            &event(&command, outcome),
            true
        ));
    }
    for actual in [
        None,
        Some("https://example.test/notes?q=one%20two"),
        Some("https://example.test/notes?q=one+two#end"),
        Some("https://example.test/login"),
        Some("https://example.test.evil.invalid/notes?q=one%20two#end"),
    ] {
        let mut changed = success.clone();
        changed.url = actual.map(String::from);
        assert!(!matches_navigation(&command, &changed, true));
    }
    for field in 0..5 {
        let mut changed = success.clone();
        match field {
            0 => changed.command.key.profile = "other".into(),
            1 => changed.command.key.tab = "other".into(),
            2 => changed.command.generation += 1,
            3 => changed.command.kind = Kind::Reload,
            _ => changed.command.url = None,
        }
        assert!(!matches_navigation(&command, &changed, true));
    }
}

#[test]
fn unsafe_urls_and_request_types_never_enter_recovery_or_the_background_queue() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut policy = Policy::new(true);
    for source in [Navigation::Form, Navigation::Unknown] {
        assert!(matches!(
            store.save(record(1), RecordKind::Unload, source),
            Err(Error::UnsafeNavigation)
        ));
        assert!(matches!(
            policy.enqueue(open(1), source),
            Err(Error::UnsafeNavigation)
        ));
    }
    for url in [
        "",
        "//example.test",
        "data:text/plain,hello",
        "javascript:void(0)",
        "file:///tmp/test",
        "https:///page",
        "https://example.test:65536/",
        "http://user@example.test/",
        "https://example.test\\@other.test/",
        "https://example.test/\r\n",
        "http://127.1/",
        "https://example..test/",
        "http://[::1]extra/",
        "http://0x7f000001/",
    ] {
        let mut saved = record(1);
        saved.url = url.into();
        let mut command = open(1);
        command.url = Some(url.into());
        assert!(
            matches!(
                store.save(saved, RecordKind::Temporary, Navigation::Get),
                Err(Error::UnsafeNavigation)
            ),
            "{url}"
        );
        assert!(!matches_navigation(
            &command,
            &event(&command, Outcome::Succeeded),
            true
        ));
        assert!(matches!(
            policy.enqueue(command, Navigation::Get),
            Err(Error::UnsafeNavigation)
        ));
    }
    assert!(policy.pump(0, Pressure::Warning).starts.is_empty());
    assert_eq!(store.entries().count(), 0);
}
