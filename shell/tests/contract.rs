use odin_shell::{request, title, Action, Decisions, Layout, Pin, Safety, Tab, Workspace};
use serde_json::{json, Value};

fn workspace(ids: &[&str]) -> Workspace {
    let mut state = Workspace::default();
    for id in ids {
        state.apply(Action::Open { id: (*id).into() }).unwrap();
    }
    state
}

fn order(state: &Workspace) -> Vec<&str> {
    state.tabs.iter().map(|t| t.active.as_str()).collect()
}

fn command(state: &mut Workspace, action: Value) {
    let message = json!({"op":"workspace", "state":state, "action":action});
    let reply = request(&serde_json::to_vec(&message).unwrap()).unwrap();
    *state = serde_json::from_value(reply).unwrap();
    state.validate().unwrap();
}

#[test]
fn split_focus_unlink_and_close_keep_a_stable_selection() {
    let mut state = workspace(&["a", "b", "c"]);
    command(&mut state, json!({"op":"split", "id":"a"}));
    assert_eq!(order(&state), ["b", "c"]);
    assert_eq!(state.active(), Some("c"));
    assert_eq!(state.peer(), Some("a"));
    command(&mut state, json!({"op":"select", "id":"a"}));
    command(&mut state, json!({"op":"ratio", "ratio":0.62}));
    assert_eq!(state.peer(), Some("c"));
    assert_eq!(state.current().unwrap().pages, ["c", "a"]);
    assert_eq!(title("Right", Some("Left")), "Right + Left");
    command(&mut state, json!({"op":"cycle", "delta":1}));
    assert_eq!(state.active(), Some("b"));
    command(&mut state, json!({"op":"cycle", "delta":-1}));
    assert_eq!(state.active(), Some("a"));
    assert_eq!(state.current().unwrap().ratio, 0.62);
    command(&mut state, json!({"op":"unlink"}));
    assert_eq!(order(&state), ["b", "c", "a"]);
    assert_eq!(state.active(), Some("a"));
    assert_eq!(state.tabs[1].ratio, 0.62);
    assert_eq!(state.current().unwrap().ratio, 0.5);
    command(&mut state, json!({"op":"split", "id":"c"}));
    command(&mut state, json!({"op":"close", "id":"a", "whole":false}));
    assert_eq!(state.active(), Some("c"));
    assert_eq!(state.peer(), None);
    command(&mut state, json!({"op":"split", "id":"b"}));
    command(&mut state, json!({"op":"close", "id":"b", "whole":true}));
    assert_eq!(state, Workspace::default());
}

#[test]
fn closing_inactive_and_adjacent_tabs_and_wrapping_the_strip() {
    let mut state = workspace(&["a", "b", "c", "d"]);
    command(&mut state, json!({"op":"select_index", "index":1}));
    command(&mut state, json!({"op":"close", "id":"b", "whole":false}));
    assert_eq!(state.active(), Some("c"));
    command(&mut state, json!({"op":"close", "id":"a", "whole":false}));
    assert_eq!(state.active(), Some("c"));
    state.apply(Action::Cycle { delta: i32::MAX }).unwrap();
    assert_eq!(state.active(), Some("d"));
    state.apply(Action::Cycle { delta: i32::MIN }).unwrap();
    assert_eq!(state.active(), Some("d"));
    command(&mut state, json!({"op":"close", "id":"d", "whole":false}));
    assert_eq!(state.active(), Some("c"));
}

#[test]
fn grouped_moves_keep_whole_blocks_and_selection() {
    for count in [24, 38] {
        let mut state = Workspace::default();
        for n in 0..count {
            state.apply(Action::Open { id: n.to_string() }).unwrap();
        }
        for n in 1..=8 {
            let group = if n <= 5 { " Trails " } else { "Tickets" };
            command(
                &mut state,
                json!({"op":"group", "id":n.to_string(), "group":group}),
            );
        }
        command(&mut state, json!({"op":"fold", "group":"Trails"}));
        command(&mut state, json!({"op":"reorder", "id":"1", "delta":1}));
        command(&mut state, json!({"op":"reorder", "id":"5", "delta":1}));
        assert_eq!(
            &order(&state)[count - 8..],
            ["6", "7", "8", "2", "1", "3", "4", "5"]
        );
        command(&mut state, json!({"op":"reorder", "id":"2", "delta":-1}));
        assert_eq!(
            &order(&state)[count - 8..],
            ["2", "1", "3", "4", "5", "6", "7", "8"]
        );
        command(&mut state, json!({"op":"select", "id":"1"}));
        assert!(state.folded.contains("Trails"));
        command(&mut state, json!({"op":"split", "id":"2"}));
        command(&mut state, json!({"op":"unlink"}));
        assert_eq!(state.current().unwrap().group.as_deref(), Some("Trails"));
        assert_eq!(state.tabs[count - 7].group.as_deref(), Some("Trails"));
        command(&mut state, json!({"op":"pin", "id":"1", "pin":"profile"}));
        assert_eq!(state.tabs[0].pin, Pin::Profile);
        assert_eq!(state.active(), Some("1"));
        assert_eq!(state.tabs[0].group, None);
        command(&mut state, json!({"op":"reorder", "id":"1", "delta":1}));
        assert_eq!(state.tabs[0].active, "1");
        command(
            &mut state,
            json!({"op":"group", "id":"1", "group":"Trails"}),
        );
        assert_eq!(state.current().unwrap().pin, Pin::None);
        assert!(state.folded.is_empty());
    }
}

#[test]
fn groups_are_bounded_and_removed_when_the_last_member_leaves() {
    let mut state = workspace(&["a", "b", "c"]);
    command(
        &mut state,
        json!({"op":"group", "id":"b", "group":" 日".trim().repeat(80)}),
    );
    let name = "日".repeat(48);
    assert_eq!(state.tabs[2].group.as_ref(), Some(&name));
    command(&mut state, json!({"op":"fold", "group":name}));
    command(&mut state, json!({"op":"split", "id":"b"}));
    assert!(state.folded.is_empty());
    command(&mut state, json!({"op":"pin", "id":"c", "pin":"project"}));
    command(&mut state, json!({"op":"pin", "id":"a", "pin":"profile"}));
    command(&mut state, json!({"op":"unlink"}));
    assert_eq!(order(&state), ["c", "a", "b"]);
    assert_eq!(state.tabs[2].pin, Pin::None);
}

#[test]
fn invalid_commands_leave_the_workspace_untouched() {
    let mut state = workspace(&["a", "b", "c"]);
    state
        .apply(Action::Pin {
            id: "a".into(),
            pin: Pin::Project,
        })
        .unwrap();
    let original = state.clone();
    for action in [
        Action::Open { id: "a".into() },
        Action::Open { id: "".into() },
        Action::Select {
            id: "missing".into(),
        },
        Action::SelectIndex { index: 3 },
        Action::Split { id: "c".into() },
        Action::Split { id: "a".into() },
        Action::Unlink,
        Action::Close {
            id: "unknown".into(),
            whole: false,
        },
        Action::Fold {
            group: "unknown".into(),
        },
    ] {
        assert!(state.apply(action).is_err());
        assert_eq!(state, original);
    }
    state.apply(Action::Split { id: "b".into() }).unwrap();
    let original = state.clone();
    for ratio in [f64::NAN, f64::INFINITY, -1.0, 2.0] {
        assert!(state.apply(Action::Ratio { ratio }).is_err());
        assert_eq!(state, original);
    }
    assert!(state.apply(Action::Open { id: "b".into() }).is_err());
    assert_eq!(state, original);
}

#[test]
fn invalid_snapshots_cannot_be_repaired_by_submitting_an_action() {
    let state = workspace(&["a", "b", "c"]);
    let corruptions: [fn(&mut Workspace); 8] = [
        |s| s.tabs.push(Tab::new("a".into())),
        |s| s.tabs[0].active = "c".into(),
        |s| s.tabs[0].pages.clear(),
        |s| s.tabs[0].pages.extend(["d".into(), "e".into()]),
        |s| s.tabs[1].pin = Pin::Profile,
        |s| {
            s.tabs[0].group = Some("g".into());
            s.tabs[2].group = Some("g".into());
        },
        |s| {
            s.folded.insert("missing".into());
        },
        |s| s.selected = None,
    ];
    for corrupt in corruptions {
        let mut bad = state.clone();
        corrupt(&mut bad);
        let snapshot = bad.clone();
        assert!(bad.apply(Action::Open { id: "new".into() }).is_err());
        assert_eq!(bad, snapshot);
    }
}

#[test]
fn split_and_library_layout_cover_mac_widths_and_bad_ratios() {
    for width in (510..=1900).step_by(5).map(f64::from) {
        for ratio in [0.01, 0.4, 0.5, 0.99, f64::NAN, f64::INFINITY] {
            let layout = Layout::new(width, true, ratio, true);
            assert_eq!(layout.overlay, width < 1050.0);
            assert_eq!(layout.collapsed, width < 730.0);
            if layout.collapsed {
                assert_eq!((layout.left, layout.right), (width, 0.0));
            } else {
                assert!(layout.left >= 360.0 && layout.right >= 360.0);
                assert_eq!(layout.left + layout.right + 10.0 + layout.sidebar, width);
            }
        }
    }
    assert_eq!(Layout::new(731.0, true, 0.5, false).left, 361.0);
    assert!(Layout::new(679.0, false, 0.5, true).overlay);
    assert_eq!(Layout::new(680.0, false, 0.5, true).left, 360.0);
    assert_eq!(Layout::new(f64::NAN, true, 0.5, false).left, 0.0);
}

#[test]
fn archive_and_get_decisions_fail_closed_independently() {
    let input = Safety {
        ready: true,
        protected: false,
        automatic: true,
        split: false,
        link_only: false,
        persisted: true,
        confirmed: true,
        unchanged: true,
        pending_get: false,
        confirmed_get: true,
    };
    assert_eq!(
        input.decide(),
        Decisions {
            archive: true,
            close: true,
            replay_get: true
        }
    );
    for unsafe_page in [
        Safety {
            split: true,
            ..input
        },
        Safety {
            link_only: true,
            ..input
        },
        Safety {
            ready: false,
            ..input
        },
        Safety {
            automatic: false,
            ..input
        },
        Safety {
            protected: true,
            ..input
        },
    ] {
        assert!(!unsafe_page.decide().archive && !unsafe_page.decide().close);
    }
    for unverified in [
        Safety {
            persisted: false,
            ..input
        },
        Safety {
            confirmed: false,
            ..input
        },
        Safety {
            unchanged: false,
            ..input
        },
    ] {
        assert!(unverified.decide().archive && !unverified.decide().close);
    }
    assert!(
        !Safety {
            confirmed_get: false,
            ..input
        }
        .decide()
        .replay_get
    );
    assert!(
        !Safety {
            ready: false,
            ..input
        }
        .decide()
        .replay_get
    );
    let pending = Safety {
        pending_get: true,
        protected: false,
        ..Safety::default()
    };
    assert!(pending.decide().replay_get);
    assert!(
        !Safety {
            protected: true,
            ..pending
        }
        .decide()
        .replay_get
    );
}

#[test]
fn wire_contract_accepts_only_supported_queries() {
    assert_eq!(
        request(br#"{"op":"layout","width":1050,"ratio":0.5,"split":true,"show_library":true}"#)
            .unwrap(),
        json!({"overlay":false, "collapsed":false, "sidebar":320.0, "left":360.0, "right":360.0})
    );
    assert_eq!(
        request(br#"{"op":"title","active":"A"}"#).unwrap(),
        json!({"title":"A"})
    );
    assert_eq!(
        request(br#"{"op":"title","active":"B","peer":"A"}"#).unwrap(),
        json!({"title":"B + A"})
    );
    assert_eq!(
        request(br#"{"op":"safety","ready":true,"protected":false,"confirmed_get":true}"#).unwrap(),
        json!({"archive":false,"close":false,"replay_get":true})
    );
    assert_eq!(request(br#"{"op":"safety","ready":true,"protected":false,"automatic":true,"split":false,"link_only":false,"persisted":true,"confirmed":true,"unchanged":true}"#).unwrap(),
        json!({"archive":true,"close":true,"replay_get":false}));
    for malformed in [
        r#"{"op":"unknown"}"#,
        r#"{"op":"safety","ready":true,"confirmed_get":true}"#,
        r#"{"op":"safety","ready":true,"protected":false,"confirm_get":true}"#,
        r#"{"op":"safety","ready":true,"protected":true,"protected":false}"#,
        r#"{"op":"title","active":"A","peer":3}"#,
        r#"{"op":"layout","width":1050,"ratio":1e999,"split":true,"show_library":true}"#,
        r#"{"op":"workspace","state":{"tabs":[],"folded":[]},"action":{"op":"split","id":"x"}}"#,
    ] {
        assert!(request(malformed.as_bytes()).is_err(), "{malformed}");
    }
}
