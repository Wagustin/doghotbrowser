use crate::{random::random, KeyEvent, Pace};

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

/// Plans text according to the configured pace while keeping Unicode intact.
pub fn typing_plan_with_pace(text: &str, seed: u64, pace: Pace) -> Vec<KeyEvent> {
    match pace {
        Pace::Human => typing_plan(text, 55, seed),
        Pace::Fast => {
            let mut rng = seed.max(1);
            let mut now = 0_u32;
            text.chars()
                .map(|ch| {
                    let gap = 14 + (random(&mut rng) * 14.0) as u32;
                    let hold = 18 + (random(&mut rng) * 12.0) as u32;
                    now += gap;
                    let event = KeyEvent {
                        ch,
                        down_ms: now,
                        hold_ms: hold,
                    };
                    now += hold;
                    event
                })
                .collect()
        }
    }
}
