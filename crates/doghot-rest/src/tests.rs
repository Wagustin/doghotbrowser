use super::*;

fn input(last: u64) -> RestInput {
    RestInput {
        last_agent_ms: last,
        last_human_ms: 0,
        tabs: vec![TabInfo {
            id: 1,
            target_id: "t-1".into(),
            ..Default::default()
        }],
    }
}

#[test]
fn transitions_active_light_deep_and_back() {
    let mut m = RestMachine::new(RestConfig {
        light_after_ms: 5,
        deep_after_ms: 10,
        ..Default::default()
    });
    assert!(m.tick(4, &input(0)).is_empty());
    assert_eq!(m.tick(5, &input(0)), vec![RestEffect::Freeze("t-1".into())]);
    assert!(m.tick(10, &input(0)).contains(&RestEffect::PauseBrowser));
    assert_eq!(m.tick(11, &input(11)), vec![RestEffect::ResumeBrowser]);
}

#[test]
fn protected_tabs_are_never_discarded_or_frozen() {
    let mut m = RestMachine::new(RestConfig {
        light_after_ms: 1,
        deep_after_ms: 2,
        ..Default::default()
    });
    for tab in [
        TabInfo {
            id: 1,
            target_id: "p1".into(),
            pinned: true,
            ..Default::default()
        },
        TabInfo {
            id: 2,
            target_id: "p2".into(),
            has_session: true,
            ..Default::default()
        },
        TabInfo {
            id: 3,
            target_id: "p3".into(),
            audible: true,
            ..Default::default()
        },
        TabInfo {
            id: 4,
            target_id: "p4".into(),
            dirty_form: true,
            ..Default::default()
        },
        TabInfo {
            id: 5,
            target_id: "p5".into(),
            downloading: true,
            ..Default::default()
        },
    ] {
        let effects = m.tick(
            3,
            &RestInput {
                last_agent_ms: 0,
                last_human_ms: 0,
                tabs: vec![tab.clone()],
            },
        );
        assert!(!effects.iter().any(
            |e| matches!(e, RestEffect::Discard(id) | RestEffect::Freeze(id) if id == &tab.target_id)
        ));
    }
}

#[test]
fn expired_proposals_and_heavy_tabs_use_stable_target_id() {
    let cfg = RestConfig {
        light_after_ms: 1,
        deep_after_ms: 2,
        proposal_ttl_ms: 3,
        heavy_bg_mb: 300,
        heavy_bg_for_ms: 10,
        kill_tab_mb: 700,
    };
    let mut m = RestMachine::new(cfg);
    let base = RestInput {
        last_agent_ms: 0,
        last_human_ms: 0,
        tabs: vec![TabInfo {
            id: 8,
            target_id: "tab-8".into(),
            ..Default::default()
        }],
    };
    assert!(m
        .tick(2, &base)
        .iter()
        .any(|e| matches!(e, RestEffect::Propose(p) if p.target_id == "tab-8")));
    let shifted = RestInput {
        last_agent_ms: 0,
        last_human_ms: 0,
        tabs: vec![TabInfo {
            id: 0,
            target_id: "tab-8".into(),
            ..Default::default()
        }],
    };
    assert_eq!(
        m.tick(5, &shifted),
        vec![RestEffect::Discard("tab-8".into())]
    );
    let heavy = RestInput {
        tabs: vec![TabInfo {
            id: 1,
            target_id: "tab-heavy".into(),
            memory_mb: 350,
            background_since_ms: Some(0),
            ..Default::default()
        }],
        ..base.clone()
    };
    assert!(m
        .tick(12, &heavy)
        .contains(&RestEffect::Discard("tab-heavy".into())));
    let huge = RestInput {
        tabs: vec![TabInfo {
            id: 9,
            target_id: "tab-9".into(),
            memory_mb: 701,
            ..Default::default()
        }],
        ..base
    };
    assert!(m
        .tick(13, &huge)
        .contains(&RestEffect::Discard("tab-9".into())));
    let mut in_use = huge;
    in_use.tabs[0].active = true;
    assert!(!m
        .tick(14, &in_use)
        .contains(&RestEffect::Discard("tab-9".into())));
}

#[test]
fn a_pinned_tab_outlives_any_weight_and_the_browser_still_rests() {
    let mut m = RestMachine::new(RestConfig {
        light_after_ms: 1,
        deep_after_ms: 2,
        ..Default::default()
    });
    let tab = TabInfo {
        id: 1,
        target_id: "kept".into(),
        pinned: true,
        memory_mb: 900,
        ..Default::default()
    };
    let effects = m.tick(
        2,
        &RestInput {
            last_agent_ms: 0,
            last_human_ms: 0,
            tabs: vec![tab],
        },
    );
    assert_eq!(effects, vec![RestEffect::PauseBrowser]);
}
