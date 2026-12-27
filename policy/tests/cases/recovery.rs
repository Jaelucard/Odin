use super::*;

#[test]
fn a_later_pressure_save_cannot_replace_an_unresolved_recovery_with_a_login_page() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = Policy::new(true);
    let original = tab(1);
    let critical = Pressure::Critical;
    policy
        .prepare_unload(&mut store, critical, &original, record(1))
        .unwrap();
    let restore = store
        .begin_restore(&original.key, &original.key, 2)
        .unwrap();
    let mut login = original.clone();
    login.generation = 2;
    login.url = "https://example.test/sign-in".into();
    let mut result = event(&restore, Outcome::Succeeded);
    result.url = Some(login.url.clone());
    assert_eq!(
        store.ack(&original.key, &result, true).unwrap(),
        Ack::Retained
    );
    let replacement = Recovery::from_tab(&login).unwrap();
    assert!(matches!(
        policy.prepare_unload(&mut store, critical, &login, replacement),
        Err(Error::Conflict)
    ));
    drop(store);
    let mut store = scratch.store();
    assert_eq!(store.read(&original.key).unwrap(), Some(&record(1)));
    let retry = store
        .begin_restore(&original.key, &original.key, 3)
        .unwrap();
    assert_eq!(retry.url, Some(original.url));
}

#[test]
fn failed_offline_ambiguous_login_and_cancelled_restores_stay_retryable() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let saved = key(1);
    let target = key(2);
    store
        .save(record(1), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    for attempt in 1..=6 {
        let command = store.begin_restore(&saved, &target, attempt).unwrap();
        let mut result = event(&command, Outcome::Succeeded);
        let mut confirmed = true;
        match attempt {
            1 => {
                result.outcome = Outcome::Failed;
                result.detail = Some("offline".into());
            }
            2 => result.outcome = Outcome::Unsupported,
            3 => result.url = None,
            4 => result.url = Some("https://example.test/login".into()),
            5 => confirmed = false, // same-URL login page or unverified content
            _ => store.cancel(&target),
        }
        let expected = if attempt == 6 {
            Ack::Ignored
        } else {
            Ack::Retained
        };
        assert_eq!(store.ack(&saved, &result, confirmed).unwrap(), expected);
        assert_eq!(
            store
                .ack(&saved, &event(&command, Outcome::Succeeded), true)
                .unwrap(),
            Ack::Ignored
        );
        assert_eq!(store.read(&saved).unwrap(), Some(&record(1)));
        drop(store);
        store = scratch.store();
        assert_eq!(store.read(&saved).unwrap(), Some(&record(1)));
        assert!(matches!(
            store.begin_restore(&saved, &target, attempt),
            Err(Error::Stale)
        ));
    }
    let command = store.begin_restore(&saved, &target, 7).unwrap();
    assert_eq!(
        store
            .ack(&saved, &event(&command, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Consumed
    );
}

#[test]
fn attempts_are_bound_to_the_saved_key_current_target_and_generation() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let saved = key(1);
    let target = key(2);
    store
        .save(record(1), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    store
        .save(record(3), RecordKind::Permanent, Navigation::Get)
        .unwrap();
    let first = store.begin_restore(&saved, &target, 1).unwrap();
    assert!(matches!(
        store.begin_restore(&key(3), &target, 2),
        Err(Error::Conflict)
    ));
    let second = store.begin_restore(&saved, &target, 2).unwrap();
    let current = store.begin_restore(&saved, &key(4), 1).unwrap();
    for stale in [first, second] {
        assert_eq!(
            store
                .ack(&saved, &event(&stale, Outcome::Succeeded), true)
                .unwrap(),
            Ack::Ignored
        );
    }
    let right = event(&current, Outcome::Succeeded);
    let mut wrong = right.clone();
    wrong.command.key.profile = "other".into();
    assert_eq!(store.ack(&saved, &wrong, true).unwrap(), Ack::Ignored);
    assert_eq!(store.ack(&key(3), &right, true).unwrap(), Ack::Ignored);
    assert_eq!(store.read(&saved).unwrap(), Some(&record(1)));
    assert_eq!(store.ack(&saved, &right, true).unwrap(), Ack::Consumed);
    let permanent = store.begin_restore(&key(3), &key(5), 1).unwrap();
    assert_eq!(
        store
            .ack(&key(3), &event(&permanent, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Permanent
    );
    drop(store);
    let store = scratch.store();
    assert!(store.read(&saved).unwrap().is_none());
    assert_eq!(store.read(&key(3)).unwrap(), Some(&record(3)));
}

#[test]
fn failed_ack_write_preserves_the_record_and_can_be_retried() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let key = key(1);
    store
        .save(record(1), RecordKind::Unload, Navigation::Get)
        .unwrap();
    let command = store.begin_restore(&key, &key, 2).unwrap();
    let result = event(&command, Outcome::Succeeded);
    let snapshot = scratch.snapshot();
    let prior = fs::read(&snapshot).unwrap();
    let obstruction = snapshot.with_extension("next");
    fs::create_dir(&obstruction).unwrap();
    assert!(matches!(store.ack(&key, &result, true), Err(Error::Io(_))));
    assert_eq!(store.read(&key).unwrap(), Some(&record(1)));
    assert_eq!(fs::read(&snapshot).unwrap(), prior);
    fs::remove_dir(&obstruction).unwrap();
    assert_eq!(store.ack(&key, &result, true).unwrap(), Ack::Consumed);
    drop(store);
    assert!(scratch.store().read(&key).unwrap().is_none());
}

#[cfg(windows)]
#[test]
fn real_rename_failure_retains_the_entry_after_view_rejection_and_restart() {
    use std::os::windows::fs::OpenOptionsExt;

    let scratch = Scratch::new();
    let mut store = scratch.store();
    let key = key(1);
    store
        .save(record(1), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    let command = store.begin_restore(&key, &key, 2).unwrap();
    let success = event(&command, Outcome::Succeeded);
    let snapshot = scratch.snapshot();
    let prior = fs::read(&snapshot).unwrap();
    // Keep a read handle open without delete sharing on this synthetic file.
    // The staged file can be written and synced, but Windows rejects the rename.
    let reader = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&snapshot)
        .unwrap();
    assert!(matches!(store.ack(&key, &success, true), Err(Error::Io(_))));
    drop(reader);
    assert!(snapshot.with_extension("next").is_file());
    assert_eq!(fs::read(&snapshot).unwrap(), prior);
    assert_eq!(store.read(&key).unwrap(), Some(&record(1)));
    store.cancel(&key);
    assert_eq!(store.ack(&key, &success, true).unwrap(), Ack::Ignored);
    drop(store);

    let mut reopened = scratch.store();
    assert_eq!(reopened.read(&key).unwrap(), Some(&record(1)));
    let retry = reopened.begin_restore(&key, &key, 3).unwrap();
    assert_eq!(
        reopened
            .ack(&key, &event(&retry, Outcome::Succeeded), true)
            .unwrap(),
        Ack::Consumed
    );
    drop(reopened);
    assert!(scratch.store().read(&key).unwrap().is_none());
}

#[test]
fn private_pages_are_ephemeral_and_profile_identity_is_preserved() {
    let scratch = Scratch::new();
    assert!(matches!(
        Store::open(&scratch.0, "test", Scope::Private),
        Err(Error::Private)
    ));
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
    let private = Tab {
        private: true,
        ..tab(1)
    };
    assert!(matches!(Recovery::from_tab(&private), Err(Error::Private)));
    assert!(matches!(
        SessionPage::from_tab(&private),
        Err(Error::Private)
    ));
    let mut first = scratch.store();
    assert!(matches!(
        Store::open(&scratch.0, "test", Scope::Regular),
        Err(Error::Io(_))
    ));
    let mut second = Store::open(&scratch.0, "TEST", Scope::Regular).unwrap();
    let saved = record(1);
    let mut other = saved.clone();
    other.key.profile = "TEST".into();
    other.title = "different profile".into();
    first
        .save(saved.clone(), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    assert!(matches!(
        first.save(other.clone(), RecordKind::Unload, Navigation::Get),
        Err(Error::WrongProfile)
    ));
    assert!(matches!(
        first.begin_restore(&saved.key, &other.key, 2),
        Err(Error::WrongProfile)
    ));
    assert!(matches!(second.read(&saved.key), Err(Error::WrongProfile)));
    second
        .save(other.clone(), RecordKind::Permanent, Navigation::Get)
        .unwrap();
    drop(first);
    drop(second);
    assert_eq!(scratch.store().read(&saved.key).unwrap(), Some(&saved));
    let second = Store::open(&scratch.0, "TEST", Scope::Regular).unwrap();
    assert_eq!(second.read(&other.key).unwrap(), Some(&other));
    // A profile ID is always data. Even path-like IDs cannot create subdirectories.
    let _odd = Store::open(&scratch.0, "a/../b", Scope::Regular).unwrap();
    assert!(fs::read_dir(&scratch.0)
        .unwrap()
        .all(|e| e.unwrap().file_type().unwrap().is_file()));
}

#[test]
fn stale_or_unsupported_saves_never_replace_a_better_record() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut current = record(1);
    current.generation = 8;
    store
        .save(current.clone(), RecordKind::Unload, Navigation::Get)
        .unwrap();
    assert!(matches!(
        store.save(record(1), RecordKind::Unload, Navigation::Get),
        Err(Error::Stale)
    ));
    let mut bad = current.clone();
    bad.version += 1;
    assert!(matches!(
        store.save(bad, RecordKind::Unload, Navigation::Get),
        Err(Error::UnsupportedVersion)
    ));
    let mut different = current.clone();
    different.url = tab(2).url;
    assert!(matches!(
        store.save(different, RecordKind::Unload, Navigation::Get),
        Err(Error::Stale)
    ));
    assert!(matches!(
        store.begin_restore(&key(1), &key(2), 9),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        store.begin_restore(&key(1), &key(1), 8),
        Err(Error::Stale)
    ));
    assert_eq!(store.read(&key(1)).unwrap(), Some(&current));
    let mut at_limit = record(2);
    at_limit.generation = u64::MAX;
    store
        .save(at_limit, RecordKind::Unload, Navigation::Get)
        .unwrap();
    assert!(matches!(
        store.next_generation(&key(2)),
        Err(Error::GenerationExhausted)
    ));
    assert!(matches!(
        store.begin_restore(&key(2), &key(2), 1),
        Err(Error::GenerationExhausted)
    ));
}

#[test]
fn records_survive_reopen_with_metadata_and_only_a_matching_ack_removes_one() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut saved = record(1);
    saved.icon = Some("icon:fixture-1".into());
    saved.scroll_y = Some(4_000);
    saved.history = vec![tab(0).url, tab(1).url];
    saved.last_visit_ms = Some(18_000);
    saved.visit_count = Some(42);
    store
        .save(saved.clone(), RecordKind::Temporary, Navigation::Get)
        .unwrap();
    drop(store);
    let mut store = scratch.store();
    assert_eq!(store.read(&saved.key).unwrap(), Some(&saved));
    assert_eq!(
        store.entries().collect::<Vec<_>>(),
        [(RecordKind::Temporary, &saved)]
    );
    let target = key(2);
    let command = store.begin_restore(&saved.key, &target, 1).unwrap();
    assert_eq!(command.key, target);
    assert_eq!(command.url.as_ref(), Some(&saved.url));
    for outcome in [Outcome::Started, Outcome::Updated] {
        assert_eq!(
            store
                .ack(&saved.key, &event(&command, outcome), true)
                .unwrap(),
            Ack::Ignored
        );
    }
    let success = event(&command, Outcome::Succeeded);
    assert_eq!(
        store.ack(&saved.key, &success, true).unwrap(),
        Ack::Consumed
    );
    assert_eq!(store.ack(&saved.key, &success, true).unwrap(), Ack::Ignored);
    drop(store);
    assert!(scratch.store().read(&saved.key).unwrap().is_none());
}
