use super::*;

fn input(now: u64) -> RestInput {
    RestInput {
        last_agent_ms: now,
        last_human_ms: now,
        tabs: vec![TabInfo {
            id: 1,
            ..Default::default()
        }],
    }
}

#[test]
fn transitions_at_boundaries_and_wakes() {
    let mut m = RestMachine::new(RestConfig {
        light_after_ms: 5,
        deep_after_ms: 10,
        ..Default::default()
    });
    assert_eq!(m.tick(5, &input(0)), vec![RestEffect::Freeze(1)]);
    assert_eq!(
        m.tick(10, &input(0)).first(),
        Some(&RestEffect::PauseBrowser)
    );
    assert_eq!(m.tick(11, &input(11)), vec![RestEffect::ResumeBrowser]);
    assert_eq!(m.state(), RestState::Active);
}

#[test]
fn protected_tabs_are_not_frozen_or_discarded() {
    let mut m = RestMachine::new(RestConfig {
        light_after_ms: 1,
        deep_after_ms: 2,
        ..Default::default()
    });
    for tab in [
        TabInfo {
            id: 1,
            pinned: true,
            ..Default::default()
        },
        TabInfo {
            id: 2,
            has_session: true,
            ..Default::default()
        },
        TabInfo {
            id: 3,
            audible: true,
            ..Default::default()
        },
        TabInfo {
            id: 4,
            dirty_form: true,
            ..Default::default()
        },
        TabInfo {
            id: 5,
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
            |e| matches!(e, RestEffect::Discard(id) | RestEffect::Freeze(id) if *id == tab.id)
        ));
    }
}

#[test]
fn expired_proposals_discard_and_large_tabs_are_proposed_first() {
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
            ..Default::default()
        }],
    };
    assert!(m
        .tick(2, &base)
        .iter()
        .any(|e| matches!(e, RestEffect::Propose(_))));
    assert_eq!(m.tick(5, &base), vec![RestEffect::Discard(8)]);
    let huge = RestInput {
        tabs: vec![TabInfo {
            id: 9,
            memory_mb: 701,
            ..Default::default()
        }],
        ..base
    };
    assert!(m.tick(6, &huge).contains(&RestEffect::Discard(9)));
}
