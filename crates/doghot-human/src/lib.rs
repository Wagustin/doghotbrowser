//! Deterministic, synthetic human input plans.
mod mouse;
mod random;
mod scroll;
mod types;
mod typing;

pub use mouse::{mouse_path, mouse_path_with_pace};
pub use scroll::{scroll_plan, scroll_plan_with_pace};
pub use types::{KeyEvent, Pace, Point, ScrollStep, TimedPoint};
pub use typing::{typing_plan, typing_plan_with_pace};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_curved_fitts_path_and_unimodal_speed() {
        let from = Point { x: 0.0, y: 0.0 };
        let to = Point { x: 300.0, y: 100.0 };
        let path = mouse_path(from, to, 40.0, 8);
        assert_eq!(path, mouse_path(from, to, 40.0, 8));
        let chord = 316.23_f32;
        assert!(path.iter().any(|p| (p.y - p.x / 3.0).abs() > chord * 0.01));
        let expected = 70.0 + 85.0 * (chord / 40.0 + 1.0).log2();
        assert!((path[path.len() - 5].t_ms as f32 - expected).abs() <= expected * 0.25);
        let movement = &path[..path.len() - 4];
        let speeds: Vec<f32> = movement
            .windows(2)
            .map(|w| {
                (w[1].x - w[0].x).hypot(w[1].y - w[0].y) / (w[1].t_ms - w[0].t_ms).max(1) as f32
            })
            .collect();
        let smooth: Vec<f32> = speeds
            .windows(3)
            .map(|w| w.iter().sum::<f32>() / 3.0)
            .collect();
        let peak = smooth
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let noise = smooth[peak] * 0.15;
        assert!(smooth[..peak].windows(2).all(|w| w[0] <= w[1] + noise));
        assert!(smooth[peak..].windows(2).all(|w| w[0] + noise >= w[1]));
    }

    #[test]
    fn fast_pace_is_quicker_than_human_pace() {
        let from = Point { x: 0.0, y: 0.0 };
        let to = Point { x: 400.0, y: 200.0 };
        let fast_m = mouse_path_with_pace(from, to, 32.0, 42, Pace::Fast);
        let human_m = mouse_path_with_pace(from, to, 32.0, 42, Pace::Human);
        assert!(fast_m.last().unwrap().t_ms < human_m.last().unwrap().t_ms);
        let fast_t = typing_plan_with_pace("hola mundo", 42, Pace::Fast);
        let human_t = typing_plan_with_pace("hola mundo", 42, Pace::Human);
        assert!(fast_t.last().unwrap().down_ms < human_t.last().unwrap().down_ms);
        assert_eq!(Pace::parse("human"), Pace::Human);
        assert_eq!(Pace::parse("fast"), Pace::Fast);
        assert_eq!(Pace::parse("unknown"), Pace::Fast);
    }

    #[test]
    fn types_unicode_exactly_with_human_cadence() {
        let text = "ñandú, ¿qué tal? Ünïcode";
        let plan = typing_plan(text, 50, 15);
        assert_eq!(plan.iter().map(|e| e.ch).collect::<String>(), text);
        let gaps: Vec<u32> = plan
            .windows(2)
            .map(|w| w[1].down_ms - w[0].down_ms)
            .collect();
        assert!(gaps.iter().all(|g| (190..=420).contains(g)));
    }

    #[test]
    fn wpm_sets_key_onset_spacing_and_allows_overlap() {
        let text = "the quick brown fox jumps over the lazy dog";
        let plan = typing_plan(text, 300, 7);
        assert_eq!(plan.iter().map(|e| e.ch).collect::<String>(), text);
        let median = 60_000.0 / (300.0 * 5.0);
        let span = plan.last().unwrap().down_ms - plan[0].down_ms;
        let avg = span as f32 / (plan.len() - 1) as f32;
        assert!((avg - median).abs() < median * 0.25);
        assert!(plan
            .windows(2)
            .any(|w| w[1].down_ms < w[0].down_ms + w[0].hold_ms));
    }

    #[test]
    fn scroll_is_seeded_and_completes_delta() {
        let plan = scroll_plan(-37, 7);
        assert_eq!(plan.iter().map(|s| s.delta).sum::<i32>(), -37);
        assert_eq!(plan, scroll_plan(-37, 7));
        let px_fast = scroll_plan_with_pace(420, 7, Pace::Fast);
        let px_human = scroll_plan_with_pace(420, 7, Pace::Human);
        assert!((3..=12).contains(&px_fast.len()));
        assert!((3..=12).contains(&px_human.len()));
        assert!(px_human.iter().all(|s| s.delta == 1));
        assert!(px_human.iter().map(|s| s.delay_ms).sum::<u32>() < 600);
        let notches = scroll_plan_with_pace(-6, 7, Pace::Human);
        assert_eq!(notches.iter().map(|s| s.delta).sum::<i32>(), -6);
    }

    #[test]
    fn human_typing_uses_rollover_on_bigrams_not_repeats() {
        let plan = typing_plan_with_pace("the rust browser ll", 42, Pace::Human);
        let has_overlap = plan
            .windows(2)
            .any(|w| w[1].down_ms < w[0].down_ms + w[0].hold_ms);
        assert!(has_overlap, "expected key rollover on common bigrams");
        let len = plan.len();
        let (l1, l2) = (plan[len - 2], plan[len - 1]);
        assert!(l2.down_ms >= l1.down_ms + l1.hold_ms);
    }
}
