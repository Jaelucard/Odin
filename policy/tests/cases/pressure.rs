use super::*;

#[test]
fn missing_or_stale_live_overrides_do_not_bypass_a_checkpoint() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut session = Session::default();
    let mut saved = SessionPage::from_tab(&tab(1)).unwrap();
    saved.keep = Some(Keep::KeepRunning);
    session.pages.push(saved);
    session
        .rules
        .set_site(&tab(1).url, Some(Keep::Automatic))
        .unwrap();
    session.rules.global = Keep::KeepLoaded;
    store.save_session(session.clone()).unwrap();
    let policy = Policy::from_store(true, &store);
    assert_eq!(policy.rules, session.rules);
    let critical = Pressure::Critical;
    assert!(matches!(
        policy.prepare_unload(&mut store, critical, &tab(1), record(1)),
        Err(Error::Protected)
    ));
    session.pages[0].keep = None;
    session.pages[0].navigation = Navigation::Form;
    store.save_session(session).unwrap();
    assert!(matches!(
        policy.prepare_unload(&mut store, critical, &tab(1), record(1)),
        Err(Error::Stale)
    ));
    assert_eq!(store.entries().count(), 0);
}

/// A release-capable test double. A live Servo view is never constructed here.
struct TestEngine {
    live: BTreeSet<PageKey>,
    supports_unload: bool,
}

impl TestEngine {
    fn new(pages: &[Tab]) -> Self {
        Self {
            live: pages.iter().map(|t| t.key.clone()).collect(),
            supports_unload: true,
        }
    }

    fn send(&mut self, store: &Store, command: PageCommand) -> PageEvent {
        assert_eq!(command.kind, Kind::Unload);
        let saved = store.read(&command.key).unwrap().expect("save before send");
        assert_eq!(saved.generation, command.generation);
        if !self.supports_unload {
            return event(&command, Outcome::Unsupported);
        }
        assert!(self.live.remove(&command.key));
        event(&command, Outcome::Succeeded)
    }
}

#[test]
fn working_sets_prefer_dormant_then_oldest_standby_and_stop_when_pressure_eases() {
    for count in [24, 38] {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = Policy::new(true);
        let mut pages: Vec<_> = (0..count).map(tab).collect();
        for (i, page) in pages.iter_mut().enumerate() {
            page.activity = match i {
                0..5 => Activity::Active,
                5..8 => Activity::Background,
                8..18 => Activity::Standby,
                _ => Activity::Dormant,
            };
            page.visible = i < 2;
        }
        pages[18].protection.push(Protection::Unsaved);
        pages[19].pinned = true;
        pages[15].last_interaction_ms = Some(0);
        pages.reverse();
        let mut engine = TestEngine::new(&pages);
        let mut released = vec![];
        for _ in 19..count {
            let page = policy.candidate(Pressure::Warning, &pages).unwrap();
            let command = policy
                .prepare_unload(
                    &mut store,
                    Pressure::Warning,
                    page,
                    Recovery::from_tab(page).unwrap(),
                )
                .unwrap();
            let result = engine.send(&store, command);
            assert_eq!(result.outcome, Outcome::Succeeded);
            pages
                .iter_mut()
                .find(|t| t.key == result.command.key)
                .unwrap()
                .load = Load::Unloaded;
            released.push(result.command.key);
        }
        assert_eq!(released, (19..count).map(key).collect::<Vec<_>>());
        assert_eq!(engine.live, (0..19).map(key).collect());
        let next = policy.candidate(Pressure::Critical, &pages).unwrap();
        assert_eq!(next.key, key(15));
        assert!(policy.candidate(Pressure::Normal, &pages).is_none());
        assert!(matches!(
            policy.prepare_unload(&mut store, Pressure::Normal, next, record(15)),
            Err(Error::Protected)
        ));
        assert!(store.read(&next.key).unwrap().is_none());
        drop(store);
        assert_eq!(scratch.store().entries().count(), count - 19);
    }
}

#[test]
fn every_hazard_protects_even_under_critical_pressure() {
    let policy = Policy::new(true);
    let mut unsafe_pages = vec![];
    for protection in [
        Protection::Unsaved,
        Protection::Draft,
        Protection::Form,
        Protection::Call,
        Protection::Media,
        Protection::Transfer,
        Protection::Uncertain,
    ] {
        unsafe_pages.push(Tab {
            protection: vec![protection],
            ..tab(0)
        });
    }
    for activity in [Activity::Active, Activity::Background, Activity::Unknown] {
        unsafe_pages.push(Tab { activity, ..tab(0) });
    }
    for load in [
        Load::Queued,
        Load::Loading,
        Load::Unloaded,
        Load::Failed,
        Load::Unknown,
    ] {
        unsafe_pages.push(Tab { load, ..tab(0) });
    }
    for navigation in [Navigation::Form, Navigation::Unknown] {
        unsafe_pages.push(Tab {
            navigation,
            ..tab(0)
        });
    }
    unsafe_pages.extend([
        Tab {
            visible: true,
            ..tab(1)
        },
        Tab {
            visible: true,
            ..tab(2)
        },
        Tab {
            private: true,
            ..tab(3)
        },
        Tab {
            generation: 0,
            ..tab(4)
        },
        Tab {
            url: "file:///tmp/fixture".into(),
            ..tab(5)
        },
    ]);
    for page in &unsafe_pages {
        assert!(!policy.can_suspend(page), "{page:?}");
    }
    unsafe_pages.push(Tab {
        last_interaction_ms: None,
        ..tab(0)
    });
    assert!(policy
        .candidate(Pressure::Critical, &unsafe_pages)
        .is_none());
}

#[test]
fn tab_over_site_over_global_and_pinning_is_orthogonal() {
    let mut policy = Policy::new(true);
    policy.rules.global = Keep::KeepRunning;
    policy
        .rules
        .set_site("https://EXAMPLE.test:443/path?q=2", Some(Keep::KeepLoaded))
        .unwrap();
    assert_eq!(
        policy.rules.resolve("https://example.test/", None),
        Keep::KeepLoaded
    );
    for other in [
        "http://example.test/",
        "https://sub.example.test/",
        "https://example.test:4430/",
    ] {
        assert_eq!(policy.rules.resolve(other, None), Keep::KeepRunning);
    }
    policy
        .rules
        .set_site("http://[::1]:8000", Some(Keep::Automatic))
        .unwrap();
    assert_eq!(
        policy.rules.resolve("http://[0:0:0:0:0:0:0:1]:8000/", None),
        Keep::Automatic
    );
    for pinned in [true, false] {
        let mut page = Tab {
            pinned,
            url: "https://example.test/page".into(),
            ..tab(1)
        };
        assert!(policy.can_suspend(&page));
        assert!(policy
            .candidate(Pressure::Critical, std::slice::from_ref(&page))
            .is_none());
        page.keep = Some(Keep::KeepRunning);
        assert!(!policy.can_suspend(&page));
        page.keep = Some(Keep::Automatic);
        assert!(policy.candidate(Pressure::Critical, &[page]).is_some());
    }
    policy.rules.set_site("https://example.test", None).unwrap();
    assert_eq!(
        policy.rules.resolve("https://example.test/", None),
        Keep::KeepRunning
    );
}

#[test]
fn release_rechecks_pressure_switch_identity_and_protection() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let mut policy = Policy::new(true);
    let critical = Pressure::Critical;
    let mut page = tab(1);
    assert!(policy
        .candidate(critical, std::slice::from_ref(&page))
        .is_some());
    page.visible = true;
    assert!(matches!(
        policy.prepare_unload(&mut store, critical, &page, record(1)),
        Err(Error::Protected)
    ));
    page.visible = false;
    policy.set_enabled(false);
    assert!(policy
        .candidate(critical, std::slice::from_ref(&page))
        .is_none());
    assert!(matches!(
        policy.prepare_unload(&mut store, critical, &page, record(1)),
        Err(Error::Protected)
    ));
    policy.set_enabled(true);
    for field in 0..4 {
        let mut stale = record(1);
        match field {
            0 => stale.key = key(2),
            1 => stale.generation += 1,
            2 => stale.url = tab(2).url,
            _ => stale.title = tab(2).title,
        }
        assert!(matches!(
            policy.prepare_unload(&mut store, critical, &page, stale),
            Err(Error::Stale)
        ));
    }
    assert_eq!(store.entries().count(), 0);
    let mut session = Session::default();
    session.rules.global = Keep::KeepRunning;
    store.save_session(session).unwrap();
    assert!(matches!(
        policy.prepare_unload(&mut store, critical, &page, record(1)),
        Err(Error::Protected)
    ));
}

#[test]
fn real_io_failure_cannot_authorize_an_unload_and_unsupported_keeps_the_page() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let policy = Policy::new(true);
    let page = tab(1);
    let mut engine = TestEngine::new(std::slice::from_ref(&page));
    store
        .save(record(2), RecordKind::Permanent, Navigation::Get)
        .unwrap();
    let snapshot = scratch.snapshot();
    let prior = fs::read(&snapshot).unwrap();
    // A directory where the staging file belongs forces an actual I/O error.
    let obstruction = snapshot.with_extension("next");
    fs::create_dir(&obstruction).unwrap();
    let result = policy.prepare_unload(&mut store, Pressure::Critical, &page, record(1));
    assert!(matches!(result, Err(Error::Io(_))));
    assert_eq!(fs::read(&snapshot).unwrap(), prior);
    assert_eq!(store.read(&page.key).unwrap(), None);
    assert!(engine.live.contains(&page.key));
    fs::remove_dir(&obstruction).unwrap();
    let command = policy
        .prepare_unload(&mut store, Pressure::Critical, &page, record(1))
        .unwrap();
    engine.supports_unload = false;
    assert_eq!(engine.send(&store, command).outcome, Outcome::Unsupported);
    assert!(engine.live.contains(&page.key));
    drop(store);
    assert_eq!(scratch.store().read(&page.key).unwrap(), Some(&record(1)));
}
