use crate::{random::random, ScrollStep};

/// Splits wheel movement into deterministic bursts of three to eight notches.
pub fn scroll_plan(delta: i32, seed: u64) -> Vec<ScrollStep> {
    let mut rng = seed.max(1);
    let mut remaining = delta;
    let mut steps = Vec::new();
    while remaining != 0 {
        let size = 3 + (random(&mut rng) * 6.0) as i32;
        let amount = remaining.signum() * remaining.abs().min(size);
        steps.push(ScrollStep {
            delta: amount,
            delay_ms: 45 + (random(&mut rng) * 76.0) as u32,
        });
        remaining -= amount;
    }
    steps
}
