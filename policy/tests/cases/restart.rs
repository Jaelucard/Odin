use super::*;
use std::process::Command;

fn session_for(id: usize) -> Session {
    Session {
        selected: Some(key(id)),
        pages: vec![SessionPage::from_tab(&tab(id)).unwrap()],
        rules: Rules::default(),
    }
}

#[test]
fn interruption_after_unload_restore_keeps_deferred_generation_checkpointable() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut session = session_for(1);
    let mut article = tab(2);
    article.read_identity = Some("000000000000abcd".into());
    let saved = Recovery::from_tab(&article).unwrap();
    session.pages.push(SessionPage::from_tab(&article).unwrap());
    store.save_session(session).unwrap();
    Policy::new(true)
        .prepare_unload(&mut store, Pressure::Critical, &article, saved.clone())
        .unwrap();
    let attempt = store.begin_restore(&article.key, &article.key, 2).unwrap();
    drop(store);
    let mut store = scratch.store();
    let starts = store.restart().unwrap();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].key, key(1));
    assert_eq!(store.session().selected, Some(key(1)));
    assert_eq!(
        store.session().pages[1].record.generation,
        attempt.generation
    );
    assert_eq!(store.read(&article.key).unwrap(), Some(&saved));
    store.save_session(store.session().clone()).unwrap();
    assert_eq!(store.activate(&article.key).unwrap().generation, 3);
}

#[test]
fn inactive_split_reservation_survives_an_interruption_without_stealing_selection() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut session = session_for(1);
    session.pages.push(SessionPage::from_tab(&tab(2)).unwrap());
    store.save_session(session).unwrap();
    assert_eq!(store.restart().unwrap()[0].key, key(1));
    assert_eq!(store.reserve_at(&key(2), 2, false).unwrap().generation, 2);
    drop(store);
    let mut store = scratch.store();
    assert_eq!(store.session().selected, Some(key(1)));
    let starts = store.restart().unwrap();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].key, key(1));
    assert!(matches!(
        store.reserve_at(&key(2), 2, false),
        Err(Error::Stale)
    ));
    assert_eq!(store.activate(&key(2)).unwrap().generation, 3);
    assert_eq!(store.session().selected, Some(key(2)));
}

#[test]
fn each_session_retry_reserves_its_own_generation_before_dispatch() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.save_session(session_for(1)).unwrap();
    assert_eq!(store.restart().unwrap()[0].generation, 2);
    assert!(matches!(store.activate_at(&key(1), 2), Err(Error::Stale)));
    let command = store.activate_at(&key(1), 4).unwrap();
    assert_eq!(command.generation, 4);
    drop(store);
    let mut reopened = scratch.store();
    assert!(matches!(
        reopened.activate_at(&key(1), 3),
        Err(Error::Stale)
    ));
    let next = reopened.restart().unwrap();
    assert_eq!(next[0].generation, 5);
    assert_eq!(next[0].url, command.url);
}

#[test]
fn process_exit_after_dispatch_leaves_a_retryable_record_and_releases_the_lock() {
    const CHILD: &str = "ODIN_SYNTHETIC_CRASH_FIXTURE";
    if let Some(directory) = std::env::var_os(CHILD) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/fixtures");
        let directory = PathBuf::from(directory);
        assert_eq!(directory.parent(), Some(root.as_path()));
        let mut store = Store::open(&directory, "test", Scope::Regular).unwrap();
        let command = store.begin_restore(&key(1), &key(1), 2).unwrap();
        assert_eq!(command.generation, 2);
        // Skip Rust destructors, including Store's in-memory attempt and File.
        std::process::exit(17);
    }
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store
        .save(record(1), RecordKind::Unload, Navigation::Get)
        .unwrap();
    drop(store);
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "restart::process_exit_after_dispatch_leaves_a_retryable_record_and_releases_the_lock",
        ])
        .env(CHILD, &scratch.0)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(17), "{result:?}");
    let mut store = scratch.store();
    assert_eq!(store.read(&key(1)).unwrap(), Some(&record(1)));
    assert_eq!(store.next_generation(&key(1)).unwrap(), 3);
    assert!(matches!(
        store.begin_restore(&key(1), &key(1), 2),
        Err(Error::Stale)
    ));
    let retry = store.begin_restore(&key(1), &key(1), 3).unwrap();
    assert_eq!(
        store
            .ack(&key(1), &event(&retry, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Consumed
    );
}

#[test]
fn interrupted_staging_and_restarts_do_not_promote_partial_or_old_attempts() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.save_session(session_for(1)).unwrap();
    let mut saved = record(1);
    saved.scroll_y = Some(420);
    store
        .save(saved.clone(), RecordKind::Unload, Navigation::Get)
        .unwrap();
    let previous = store.begin_restore(&key(1), &key(1), 2).unwrap();
    let snapshot = scratch.snapshot();
    let disk = fs::read(&snapshot).unwrap();
    drop(store);
    fs::write(snapshot.with_extension("next"), &disk[..disk.len() / 2]).unwrap();
    let mut store = scratch.store();
    assert_eq!(store.read(&key(1)).unwrap(), Some(&saved));
    assert_eq!(store.session().pages[0].record.scroll_y, Some(420));
    assert_eq!(
        store
            .ack(&key(1), &event(&previous, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Ignored
    );
    let first = store.restart().unwrap().pop().unwrap();
    assert_eq!(first.generation, 3);
    drop(store); // abrupt process exit between dispatch and ack
    let mut store = scratch.store();
    let current = store.restart().unwrap().pop().unwrap();
    assert_eq!(current.generation, 4);
    assert_eq!(
        store
            .ack(&key(1), &event(&first, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Ignored
    );
    assert_eq!(
        store
            .ack(&key(1), &event(&current, Outcome::Failed), false)
            .unwrap(),
        Ack::Retained
    );
    assert_eq!(store.read(&key(1)).unwrap(), Some(&saved));
    let retry = store.begin_restore(&key(1), &key(1), 5).unwrap();
    assert_eq!(
        store
            .ack(&key(1), &event(&retry, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Consumed
    );
    drop(store);
    let store = scratch.store();
    assert_eq!(store.session().pages.len(), 1);
    assert!(store.read(&key(1)).unwrap().is_none());
}

#[test]
fn invalid_committed_data_is_reported_and_never_silently_overwritten() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store
        .save(record(1), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    drop(store);
    let snapshot = scratch.snapshot();
    let original: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    for case in 0..7 {
        let mut damaged = original.clone();
        match case {
            0 => damaged["version"] = json!(99),
            1 => damaged["profile"] = json!("other"),
            2 => damaged["entries"]["t1"]["record"]["version"] = json!(99),
            3 => damaged["entries"]["t1"]["record"]["key"]["profile"] = json!("other"),
            4 => damaged["entries"]["t1"]["record"]["key"]["tab"] = json!("t2"),
            5 => damaged["entries"]["t1"]["navigation"] = json!("form"),
            _ => damaged["generations"]["t1"] = json!(0),
        }
        let bytes = serde_json::to_vec(&damaged).unwrap();
        fs::write(&snapshot, &bytes).unwrap();
        assert!(
            Store::open(&scratch.0, "test", Scope::Regular).is_err(),
            "case {case}"
        );
        assert_eq!(fs::read(&snapshot).unwrap(), bytes);
    }
    fs::write(&snapshot, b"{").unwrap();
    assert!(matches!(
        Store::open(&scratch.0, "test", Scope::Regular),
        Err(Error::Json(_))
    ));
    assert_eq!(fs::read(&snapshot).unwrap(), b"{");
}

#[test]
fn invalid_session_checkpoint_is_atomic_and_selected_forms_remain_placeholders() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut session = session_for(1);
    session.pages[0].navigation = Navigation::Form;
    session.rules.global = Keep::KeepRunning;
    store.save_session(session.clone()).unwrap();
    for case in 0..3 {
        let mut invalid = session.clone();
        match case {
            0 => invalid.pages.push(invalid.pages[0].clone()),
            1 => invalid.selected = Some(key(7)),
            _ => invalid.pages[0].record.key.profile = "other".into(),
        }
        assert!(store.save_session(invalid).is_err());
    }
    drop(store);
    let mut store = scratch.store();
    assert_eq!(store.session(), &session);
    assert!(store.restart().unwrap().is_empty());
    assert_eq!(store.session().pages[0].record.generation, 1);
}

#[test]
fn a_superseding_checkpoint_invalidates_an_old_success_even_without_cancel() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut session = session_for(1);
    store.save_session(session.clone()).unwrap();
    store
        .save(record(1), RecordKind::Unload, Navigation::Get)
        .unwrap();
    let command = store.begin_restore(&key(1), &key(1), 2).unwrap();
    session.pages[0].record.generation = 3;
    session.pages[0].record.url = tab(2).url;
    store.save_session(session).unwrap();
    assert_eq!(
        store
            .ack(&key(1), &event(&command, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Ignored
    );
    assert_eq!(store.read(&key(1)).unwrap(), Some(&record(1)));
}

#[test]
fn a_closed_session_target_cannot_consume_recovery_on_a_late_success() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.save_session(session_for(1)).unwrap();
    store
        .save(record(1), RecordKind::Unload, Navigation::Get)
        .unwrap();
    let command = store.begin_restore(&key(1), &key(1), 2).unwrap();
    store.save_session(Session::default()).unwrap();
    assert_eq!(
        store
            .ack(&key(1), &event(&command, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Ignored
    );
    assert_eq!(store.read(&key(1)).unwrap(), Some(&record(1)));
}

#[test]
fn a_matching_checkpoint_keeps_the_current_attempt_live() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store
        .save(record(1), RecordKind::Unload, Navigation::Get)
        .unwrap();
    let command = store.begin_restore(&key(1), &key(1), 2).unwrap();
    let mut session = session_for(1);
    session.pages[0].record.generation = command.generation;
    store.save_session(session).unwrap();
    assert_eq!(
        store
            .ack(&key(1), &event(&command, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Consumed
    );
}

#[test]
fn failed_attempt_reservation_dispatches_nothing_and_preserves_the_last_session() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.save_session(session_for(1)).unwrap();
    store
        .save(record(1), RecordKind::Unload, Navigation::Get)
        .unwrap();
    let obstruction = scratch.snapshot().with_extension("next");
    fs::create_dir(&obstruction).unwrap();
    assert!(matches!(store.restart(), Err(Error::Io(_))));
    assert!(matches!(
        store.begin_restore(&key(1), &key(1), 2),
        Err(Error::Io(_))
    ));
    assert_eq!(store.next_generation(&key(1)).unwrap(), 2);
    assert_eq!(store.session(), &session_for(1));
    fs::remove_dir(&obstruction).unwrap();
    drop(store);
    let mut store = scratch.store();
    assert_eq!(store.read(&key(1)).unwrap(), Some(&record(1)));
    let commands = store.restart().unwrap();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].generation, 2);
}

#[test]
fn regular_sessions_recreate_every_shell_but_start_only_selection_and_keep_running() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut session = Session {
        pages: (0..8)
            .map(|i| SessionPage::from_tab(&tab(i)).unwrap())
            .collect(),
        selected: Some(key(0)),
        rules: Rules::default(),
    };
    session.pages[1].pinned = true;
    session.pages[2].keep = Some(Keep::KeepLoaded);
    session.pages[3].keep = Some(Keep::KeepRunning);
    session.pages[4].record.url = "https://site.test/play".into();
    session.pages[5].record.url = "https://site.test/docs".into();
    session.pages[5].keep = Some(Keep::Automatic);
    session
        .rules
        .set_site("https://site.test", Some(Keep::KeepRunning))
        .unwrap();
    session.pages[6].keep = Some(Keep::KeepRunning);
    session.pages[6].navigation = Navigation::Form;
    session.pages[7].keep = Some(Keep::KeepRunning);
    session.pages[7].navigation = Navigation::Unknown;
    store.save_session(session.clone()).unwrap();
    drop(store);
    let mut store = scratch.store();
    assert_eq!(&session, store.session());
    let starts = store.restart().unwrap();
    assert_eq!(store.session().pages.len(), 8);
    assert_eq!(
        starts.iter().map(|c| c.key.clone()).collect::<Vec<_>>(),
        [key(0), key(3), key(4)]
    );
    assert!(starts
        .iter()
        .all(|c| c.kind == Kind::Restore && c.generation == 2));
    drop(store);
    let mut store = scratch.store();
    let second = store.restart().unwrap();
    assert_eq!(second.len(), 3);
    assert!(second.iter().all(|c| c.generation == 3));
    for id in [6, 7] {
        assert!(matches!(
            store.activate(&key(id)),
            Err(Error::UnsafeNavigation)
        ));
    }
    assert!(matches!(store.activate(&key(100)), Err(Error::Missing)));
    assert!(matches!(
        store.activate(&PageKey::new("other", "t1")),
        Err(Error::WrongProfile)
    ));
    assert_eq!(store.session().selected, Some(key(0)));
    let deferred = store.activate(&key(2)).unwrap();
    assert_eq!(deferred.key, key(2));
    assert_eq!(deferred.kind, Kind::Restore);
    assert_eq!(deferred.generation, 2);
    drop(store);
    let store = scratch.store();
    assert_eq!(store.session().selected, Some(key(2)));
    assert_eq!(store.next_generation(&key(2)).unwrap(), 3);
    assert_eq!(store.next_generation(&key(3)).unwrap(), 4);
    assert_eq!(store.next_generation(&key(4)).unwrap(), 4);
}

#[test]
fn an_abandoned_staging_alias_cannot_truncate_another_file() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store
        .save(record(1), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    let staged = scratch.snapshot().with_extension("next");
    let other = scratch.0.join("synthetic");
    fs::write(&other, b"unchanged").unwrap();
    fs::hard_link(&other, staged).unwrap();
    store
        .save(record(2), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    assert_eq!(fs::read(&other).unwrap(), b"unchanged");
    drop(store);
    assert_eq!(scratch.store().entries().count(), 2);
}
