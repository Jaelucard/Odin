//! Swift calls this on the AppKit thread. Only the policy library can authorize
//! pressure releases. Returning a command always happens after the disk commit.
use odin_policy::{
    Error, Navigation, PageCommand, PageEvent, PageKey, Policy, Pressure, RecordKind, Recovery,
    Scope, Session, SessionPage, Store, Tab,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char},
    panic::catch_unwind,
    path::PathBuf,
};

struct Runtime {
    policy: Policy,
    store: Store,
}

thread_local! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Request {
    Start {
        root: PathBuf,
        enabled: bool,
    },
    Pressure {
        pressure: Pressure,
        tabs: Vec<Tab>,
    },
    Archive {
        tab: Tab,
    },
    Restore {
        command: PageCommand,
    },
    Confirm {
        event: PageEvent,
        confirmed: bool,
        #[serde(rename = "readIdentity")]
        read_identity: Option<String>,
    },
    Cancel {
        key: PageKey,
    },
    Entries,
    Releases,
    Checkpoint {
        session: Session,
    },
    CheckpointTabs {
        tabs: Vec<Tab>,
        selected: Option<PageKey>,
        workspace: Option<odin_shell::Desktop>,
    },
    Restart,
    Activate {
        key: PageKey,
        generation: Option<u64>,
        #[serde(default)]
        background: bool,
    },
    Stop,
}

fn workspace_value(mut workspace: odin_shell::Desktop, session: &Session) -> Result<Value, Error> {
    workspace
        .reconcile(
            session
                .pages
                .iter()
                .map(|p| (p.record.key.tab.as_str(), p.pinned)),
            session.selected.as_ref().map(|key| key.tab.as_str()),
        )
        .map_err(|_| Error::InvalidRecord)?;
    Ok(serde_json::to_value(workspace)?)
}

fn respond(slot: &mut Option<Runtime>, request: Request) -> Result<Value, Error> {
    match request {
        Request::Start { root, enabled } => {
            if slot.is_some() || !root.is_absolute() {
                return Err(Error::Conflict);
            }
            let store = Store::open(root, "test", Scope::Regular)?;
            let policy = Policy::from_store(enabled, &store);
            *slot = Some(Runtime { policy, store });
            return Ok(json!(true));
        }
        Request::Stop => {
            *slot = None;
            return Ok(json!(true));
        }
        _ => {}
    }
    let Runtime { policy, store } = slot.as_mut().ok_or(Error::Missing)?;
    Ok(match request {
        Request::Pressure { pressure, tabs } => {
            let Some(tab) = policy.candidate(pressure, &tabs) else {
                return Ok(Value::Null);
            };
            let record = Recovery::from_tab(tab)?;
            let release = policy.prepare_unload(store, pressure, tab, record)?;
            json!(release)
        }
        Request::Archive { tab } => {
            if !tab.protection.is_empty()
                || tab.navigation != Navigation::Get
                || tab.load != odin_policy::Load::Ready
                || matches!(
                    tab.activity,
                    odin_policy::Activity::Background | odin_policy::Activity::Unknown
                )
            {
                return Err(Error::Protected);
            }
            let record = Recovery::from_tab(&tab)?;
            store.save(record, RecordKind::Temporary, tab.navigation)?;
            json!(true)
        }
        Request::Restore { command } => {
            let key = &command.key;
            let record = store.read(key)?.ok_or(Error::Missing)?;
            if command.kind != odin_policy::Kind::Restore
                || command.url.as_ref() != Some(&record.url)
            {
                return Err(Error::Stale);
            }
            json!(store.begin_restore(key, key, command.generation)?)
        }
        Request::Confirm {
            event,
            confirmed,
            read_identity,
        } => {
            let matches = store
                .read(&event.command.key)?
                .is_some_and(|saved| saved.read_identity == read_identity);
            json!(store.ack(&event.command.key, &event, confirmed && matches)?)
        }
        Request::Cancel { key } => {
            store.cancel(&key);
            json!(true)
        }
        Request::Entries => json!(store.entries().collect::<Vec<_>>()),
        Request::Releases => json!(
            store
                .entries()
                .filter_map(|(kind, record)| (kind == RecordKind::Unload).then_some(record))
                .collect::<Vec<_>>()
        ),
        Request::Checkpoint { session } => {
            store.save_session(session)?;
            policy.rules = store.session().rules.clone();
            json!(true)
        }
        Request::CheckpointTabs {
            tabs,
            selected,
            workspace,
        } => {
            let pages = tabs
                .iter()
                .map(SessionPage::from_tab)
                .collect::<Result<_, _>>()?;
            let session = Session {
                pages,
                selected,
                rules: store.session().rules.clone(),
            };
            let layout = workspace
                .map(|w| workspace_value(w, &session))
                .transpose()?;
            store.save_workspace(session, layout)?;
            json!(true)
        }
        Request::Activate {
            key,
            generation,
            background,
        } => json!(match (generation, background) {
            (Some(value), _) => store.reserve_at(&key, value, !background)?,
            (None, false) => store.activate(&key)?,
            (None, true) => return Err(Error::InvalidRecord),
        }),
        Request::Restart => {
            let starts = store.restart()?;
            let workspace = store
                .workspace()
                .and_then(|raw| serde_json::from_value(raw.clone()).ok())
                .and_then(|w| workspace_value(w, store.session()).ok());
            json!({"starts": starts, "session": store.session(), "workspace": workspace})
        }
        Request::Start { .. } | Request::Stop => unreachable!(),
    })
}

fn run(bytes: &[u8]) -> Result<Value, Error> {
    let request = serde_json::from_slice::<Request>(bytes)?;
    RUNTIME.with(|state| respond(&mut state.borrow_mut(), request))
}

/// # Safety
/// Input must be null or point to a NUL-terminated string valid until return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn odin_recovery_call(json: *const c_char) -> *mut c_char {
    unsafe { call_json(json, run) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn odin_shell_call(json: *const c_char) -> *mut c_char {
    unsafe { call_json(json, odin_shell::request) }
}

unsafe fn call_json<E: std::fmt::Display>(
    json: *const c_char,
    operation: fn(&[u8]) -> Result<Value, E>,
) -> *mut c_char {
    if json.is_null() {
        return std::ptr::null_mut();
    }
    let reply = catch_unwind(|| {
        let bytes = unsafe { CStr::from_ptr(json) }.to_bytes();
        let message = match operation(bytes) {
            Ok(value) => json!({"value": value}),
            Err(error) => json!({"error": error.to_string()}),
        };
        CString::new(message.to_string())
            .map(CString::into_raw)
            .unwrap_or_default()
    });
    reply.unwrap_or_default()
}

/// # Safety
/// Pass null or an outstanding allocation returned by either call exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn odin_recovery_free(reply: *mut c_char) {
    if !reply.is_null() {
        drop(unsafe { CString::from_raw(reply) });
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn restored_article_requires_the_original_content_even_after_restart() {
        let root = std::env::temp_dir().join(format!(
            "odin-read-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let mut slot = None;
        let mut call =
            |request: Value| respond(&mut slot, serde_json::from_value(request).unwrap()).unwrap();
        let key = json!({"profile":"test", "tab":"article"});
        let url = "https://example.test/article";
        let identity = "000000000000abcd";
        let tab = json!({"key":key,"generation":1,"url":url,"title":"Article",
                         "activity":"standby","visible":false,"load":"ready","navigation":"get",
                         "keep":"automatic","lastInteractionMs":100,"protection":[],"readIdentity":identity});
        let start = json!({"op":"start","root":root,"enabled":true});
        call(start.clone());
        call(json!({"op":"checkpointTabs","tabs":[tab],"selected":key}));
        let pressure = |level| json!({"op":"pressure","pressure":level,"tabs":[tab]});
        assert_eq!(call(pressure("normal")), Value::Null);
        assert_eq!(call(pressure("warning"))["kind"], "unload");
        call(json!({"op":"stop"}));
        call(start);
        let restarted = call(json!({"op":"restart"}));
        let confirm = |command: Value, proof: Option<&str>| {
            json!({
                "op":"confirm","event":{"command":command,"outcome":"succeeded","url":url},
                "confirmed":true,"readIdentity":proof
            })
        };
        assert_eq!(
            call(confirm(restarted["starts"][0].clone(), None)),
            "retained"
        );
        for proof in ["0000000000001234", identity] {
            let saved = call(json!({"op":"releases"}));
            assert_eq!(saved[0]["readIdentity"], identity);
            let command = call(json!({"op":"activate","key":key}));
            let expected = if proof == identity {
                "consumed"
            } else {
                "retained"
            };
            assert_eq!(call(confirm(command, Some(proof))), expected);
        }
        assert_eq!(call(json!({"op":"releases"})), json!([]));
        call(json!({"op":"stop"}));
        for file in std::fs::read_dir(&root).unwrap() {
            std::fs::remove_file(file.unwrap().path()).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn shell_is_available_without_a_profile_and_owns_its_reply() {
        for (action, field) in [(c"{\"op\":\"workspace\",\"state\":{\"tabs\":[],\"selected\":null,\"folded\":[]},\"action\":{\"op\":\"open\",\"id\":\"test\"}}", "value"), (c"{\"op\":\"x\"}", "error")] {
            let reply = unsafe { odin_shell_call(action.as_ptr()) };
            assert!(!reply.is_null());
            let response = serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(reply) }.to_bytes()).unwrap();
            unsafe { odin_recovery_free(reply) };
            assert!(response.get(field).is_some());
            if field == "value" {
                assert_eq!(response["value"]["selected"], "test");
            }
        }
        assert!(unsafe { odin_shell_call(std::ptr::null()) }.is_null());
        assert!(run(br#"{"op":"entries"}"#).is_err());
    }
}
