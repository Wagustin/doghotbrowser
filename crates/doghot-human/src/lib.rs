//! Deterministic, synthetic human input plans.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedPoint {
    pub x: f32,
    pub y: f32,
    pub t_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyEvent {
    pub ch: char,
    pub down_ms: u32,
    pub hold_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollStep {
    pub delta: i32,
    pub delay_ms: u32,
}

fn random(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    ((*seed >> 40) as f32) / ((1_u32 << 24) as f32)
}

/// Creates a Fitts-timed, curved minimum-jerk path with a small corrective overshoot.
pub fn mouse_path(from: Point, to: Point, target_w: f32, seed: u64) -> Vec<TimedPoint> {
    let mut rng = seed.max(1);
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let distance = dx.hypot(dy);
    let width = target_w.max(1.0);
    let duration = (80.0 + 120.0 * (distance / width + 1.0).log2()).round() as u32;
    let count = ((duration as f32 / 12.0).ceil() as usize).clamp(8, 100);
    let bend = (random(&mut rng) - 0.5) * distance.max(1.0) * 0.12;
    let normal = (-dy / distance.max(1.0), dx / distance.max(1.0));
    let c1 = Point {
        x: from.x + dx / 3.0 + normal.0 * bend,
        y: from.y + dy / 3.0 + normal.1 * bend,
    };
    let c2 = Point {
        x: from.x + dx * 2.0 / 3.0 + normal.0 * bend,
        y: from.y + dy * 2.0 / 3.0 + normal.1 * bend,
    };
    let overshoot = if distance > width * 2.0 { 1.025 } else { 1.0 };
    let mut points = Vec::with_capacity(count + 2);
    for i in 0..=count {
        let u = i as f32 / count as f32;
        let t = u * u * u * (10.0 + u * (-15.0 + 6.0 * u));
        let scale = if i == count { overshoot } else { 1.0 };
        let v = t * scale;
        let one = 1.0 - v;
        let x = one.powi(3) * from.x
            + 3.0 * one.powi(2) * v * c1.x
            + 3.0 * one * v.powi(2) * c2.x
            + v.powi(3) * to.x;
        let y = one.powi(3) * from.y
            + 3.0 * one.powi(2) * v * c1.y
            + 3.0 * one * v.powi(2) * c2.y
            + v.powi(3) * to.y;
        points.push(TimedPoint {
            x,
            y,
            t_ms: (duration as f32 * u).round() as u32,
        });
    }
    if overshoot > 1.0 {
        points.push(TimedPoint {
            x: to.x,
            y: to.y,
            t_ms: duration + 24,
        });
    }
    points
}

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

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_curved_fitts_path_and_unimodal_speed() {
        let path = mouse_path(
            Point { x: 0.0, y: 0.0 },
            Point { x: 300.0, y: 100.0 },
            40.0,
            8,
        );
        assert_eq!(
            path,
            mouse_path(
                Point { x: 0.0, y: 0.0 },
                Point { x: 300.0, y: 100.0 },
                40.0,
                8
            )
        );
        let chord = 316.23_f32;
        assert!(path.iter().any(|p| (p.y - p.x / 3.0).abs() > chord * 0.01));
        let expected = 80.0 + 120.0 * (chord / 40.0 + 1.0).log2();
        assert!((path[path.len() - 2].t_ms as f32 - expected).abs() <= expected * 0.25);
        let movement = &path[..path.len() - 1];
        let speeds: Vec<f32> = movement
            .windows(2)
            .map(|w| {
                (w[1].x - w[0].x).hypot(w[1].y - w[0].y) / (w[1].t_ms - w[0].t_ms).max(1) as f32
            })
            .collect();
        let smooth: Vec<f32> = speeds
            .windows(3)
            .map(|window| window.iter().sum::<f32>() / 3.0)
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
    fn types_unicode_exactly_with_human_cadence() {
        let text = "ñandú, ¿qué tal? Ünïcode";
        let plan = typing_plan(text, 50, 15);
        assert_eq!(plan.iter().map(|e| e.ch).collect::<String>(), text);
        let mut gaps: Vec<u32> = plan
            .windows(2)
            .map(|w| w[1].down_ms - w[0].down_ms - w[0].hold_ms)
            .collect();
        gaps.sort_unstable();
        assert!((180..=260).contains(&gaps[gaps.len() / 2]));
    }

    #[test]
    fn scroll_is_seeded_and_completes_delta() {
        let plan = scroll_plan(-37, 7);
        assert_eq!(plan.iter().map(|s| s.delta).sum::<i32>(), -37);
        assert_eq!(plan, scroll_plan(-37, 7));
    }
}
