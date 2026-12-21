use crate::{random::random, KeyEvent, Pace};

/// Plans text at the requested words-per-minute; non-ASCII characters are preserved.
/// Key onsets follow the requested cadence, so holds may overlap at high speeds.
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
            let event = KeyEvent {
                ch,
                down_ms: now,
                hold_ms: 70 + (random(&mut rng) * 51.0) as u32,
            };
            now += (median * jitter * punctuation).round() as u32;
            event
        })
        .collect()
}

/// Plans text according to the configured pace with human key-rollover in Human mode.
pub fn typing_plan_with_pace(text: &str, seed: u64, pace: Pace) -> Vec<KeyEvent> {
    let mut rng = seed.max(1);
    let mut prev_down = 0_u32;
    let mut prev_up = 0_u32;
    let mut prev_ch: Option<char> = None;
    text.chars()
        .map(|ch| {
            let (down_ms, hold_ms) = match pace {
                Pace::Fast => {
                    let gap = 12 + (random(&mut rng) * 14.0) as u32;
                    let hold = 16 + (random(&mut rng) * 12.0) as u32;
                    (prev_up + gap, hold)
                }
                Pace::Human => {
                    let hold = 48 + (random(&mut rng) * 32.0) as u32;
                    let is_letter = ch.is_ascii_alphabetic();
                    let prev_letter = prev_ch.is_some_and(|p| p.is_ascii_alphabetic());
                    let can_rollover = prev_ch.is_some_and(|p| {
                        prev_letter
                            && is_letter
                            && !ch.is_ascii_uppercase()
                            && !p.is_ascii_uppercase()
                            && p != ch
                            && common_bigram(p, ch)
                    });
                    let down = if can_rollover {
                        let overlap = 10 + (random(&mut rng) * 15.0) as u32;
                        prev_up.saturating_sub(overlap).max(prev_down + 22)
                    } else if prev_ch.is_some_and(|p| ",.!?:;¿¡\n".contains(p)) {
                        prev_up + 120 + (random(&mut rng) * 90.0) as u32
                    } else if prev_ch.is_some_and(char::is_whitespace) {
                        prev_up + 75 + (random(&mut rng) * 70.0) as u32
                    } else if ch.is_ascii_uppercase() || !ch.is_alphanumeric() {
                        prev_up + 28 + (random(&mut rng) * 28.0) as u32
                    } else {
                        prev_up + 18 + (random(&mut rng) * 26.0) as u32
                    };
                    (down, hold)
                }
            };
            prev_ch = Some(ch);
            prev_down = down_ms;
            prev_up = down_ms + hold_ms;
            KeyEvent {
                ch,
                down_ms,
                hold_ms,
            }
        })
        .collect()
}

fn common_bigram(a: char, b: char) -> bool {
    matches!(
        (a.to_ascii_lowercase(), b.to_ascii_lowercase()),
        ('e', 'r')
            | ('e', 's')
            | ('e', 'n')
            | ('d', 'e')
            | ('l', 'a')
            | ('e', 'l')
            | ('a', 'r')
            | ('o', 'n')
            | ('t', 'h')
            | ('h', 'e')
            | ('i', 'n')
            | ('t', 'o')
            | ('a', 'n')
            | ('r', 'e')
            | ('r', 'u')
            | ('u', 's')
            | ('s', 't')
            | ('b', 'r')
            | ('r', 'o')
            | ('o', 'w')
            | ('c', 'h')
            | ('h', 'r')
            | ('o', 'm')
            | ('m', 'i')
            | ('i', 'u')
    )
}
