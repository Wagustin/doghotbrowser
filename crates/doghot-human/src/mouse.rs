use crate::{random::random, Pace, Point, TimedPoint};

/// Creates a Fitts-timed, curved minimum-jerk path with a small corrective overshoot.
pub fn mouse_path(from: Point, to: Point, target_w: f32, seed: u64) -> Vec<TimedPoint> {
    mouse_path_with_pace(from, to, target_w, seed, Pace::Human)
}

/// Creates a curved minimum-jerk path tuned for the selected execution pace.
pub fn mouse_path_with_pace(
    from: Point,
    to: Point,
    target_w: f32,
    seed: u64,
    pace: Pace,
) -> Vec<TimedPoint> {
    let mut rng = seed.max(1);
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let distance = dx.hypot(dy);
    let width = target_w.max(1.0);
    let duration = match pace {
        Pace::Human => (80.0 + 120.0 * (distance / width + 1.0).log2()).round() as u32,
        Pace::Fast => (45.0 + 40.0 * (distance / width + 1.0).log2())
            .clamp(70.0, 190.0)
            .round() as u32,
    };
    let count = match pace {
        Pace::Human => ((duration as f32 / 12.0).ceil() as usize).clamp(8, 100),
        Pace::Fast => ((duration as f32 / 18.0).ceil() as usize).clamp(6, 14),
    };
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
    let overshoot = if distance > width * 2.0 && pace == Pace::Human {
        1.025
    } else {
        1.0
    };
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
