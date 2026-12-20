use crate::{random::random, Pace, ScrollStep};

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

/// Smooth single-notch reading scroll. Values |delta| > 30 are treated as pixels (~85px/notch).
pub fn scroll_plan_with_pace(delta: i32, seed: u64, pace: Pace) -> Vec<ScrollStep> {
    if delta == 0 {
        return Vec::new();
    }
    let mut rng = seed.max(1);
    let sign = delta.signum();
    let notches = if delta.abs() > 30 {
        ((delta.abs() as f32 / 85.0).round() as i32).clamp(3, 12)
    } else {
        delta.abs()
    };
    let (min_ms, span_ms) = match pace {
        Pace::Fast => (16.0, 12.0),
        Pace::Human => (26.0, 26.0),
    };
    let mut steps = Vec::with_capacity(notches as usize);
    for i in 0..notches {
        let t = (i as f32 + 0.5) / notches as f32;
        // Ease-in-out: slightly slower at start/end, quicker through the middle.
        let env = 1.35 - 0.55 * (std::f32::consts::PI * t).sin();
        let jitter = 0.9 + random(&mut rng) * 0.2;
        let delay_ms = ((min_ms + span_ms * env * 0.65) * jitter).round() as u32;
        steps.push(ScrollStep {
            delta: sign,
            delay_ms,
        });
    }
    steps
}
