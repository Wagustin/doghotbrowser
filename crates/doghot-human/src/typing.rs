use crate::{random::random, KeyEvent};

/// Plans text at the requested words-per-minute; non-ASCII characters are preserved.
pub fn typing_plan(text: &str, wpm: u32, seed: u64) -> Vec<KeyEvent> {
    let mut rng = seed.max(1);
    let median = 60_000.0 / (wpm.max(1) as f32 * 5.0);
    let mut now = 0_u32;
    text.chars()
        .map(|ch| {
            let jitter = 0.82 + random(&mut rng) * 0.36;
            let punctuation = if ch.is_whitespace() {
                1.18
            } else if ",.!?:;¿¡".contains(ch) {
                1.45
            } else {
                1.0
            };
            now += (median * jitter * punctuation).round() as u32;
            let event = KeyEvent {
                ch,
                down_ms: now,
                hold_ms: 70 + (random(&mut rng) * 51.0) as u32,
            };
            now += event.hold_ms;
            event
        })
        .collect()
}
