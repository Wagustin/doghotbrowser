use crate::{random::random, Pace, Point, TimedPoint};

/// Creates a Fitts-timed, curved minimum-jerk path with damped corrective overshoot.
pub fn mouse_path(from: Point, to: Point, target_w: f32, seed: u64) -> Vec<TimedPoint> {
    mouse_path_with_pace(from, to, target_w, seed, Pace::Human)
}

/// Creates an asymmetric curved minimum-jerk path tuned for the selected pace.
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
        Pace::Human => (70.0 + 85.0 * (distance / width + 1.0).log2())
            .clamp(110.0, 520.0)
            .round() as u32,
        Pace::Fast => (40.0 + 35.0 * (distance / width + 1.0).log2())
            .clamp(65.0, 175.0)
            .round() as u32,
    };
    let count = match pace {
        Pace::Human => ((duration as f32 / 14.0).ceil() as usize).clamp(8, 60),
        Pace::Fast => ((duration as f32 / 18.0).ceil() as usize).clamp(6, 14),
    };
    let safe_dist = distance.max(1.0);
    let (ux, uy) = (dx / safe_dist, dy / safe_dist);
    let normal = (-uy, ux);
    // Two independent lateral control-point offsets give an organic asymmetric arc.
    let bend1 = (random(&mut rng) - 0.5) * safe_dist * 0.14;
    let bend2 = bend1 * 0.55 + (random(&mut rng) - 0.5) * safe_dist * 0.10;
    let do_overshoot = distance > 220.0 && distance > width * 2.0 && pace == Pace::Human;
    let goal = if do_overshoot {
        let over_px = (distance * 0.018).clamp(4.0, 14.0);
        Point {
            x: to.x + ux * over_px,
            y: to.y + uy * over_px,
        }
    } else {
        to
    };
    let gdx = goal.x - from.x;
    let gdy = goal.y - from.y;
    let c1 = Point {
        x: from.x + gdx / 3.0 + normal.0 * bend1,
        y: from.y + gdy / 3.0 + normal.1 * bend1,
    };
    let c2 = Point {
        x: from.x + gdx * 2.0 / 3.0 + normal.0 * bend2,
        y: from.y + gdy * 2.0 / 3.0 + normal.1 * bend2,
    };
    let mut points = Vec::with_capacity(count + 5);
    for i in 0..=count {
        let u = i as f32 / count as f32;
        let v = u * u * u * (10.0 + u * (-15.0 + 6.0 * u));
        let one = 1.0 - v;
        let speed_env = (std::f32::consts::PI * u).sin();
        let tremor = if i == 0 || i == count || pace == Pace::Fast {
            (0.0, 0.0)
        } else {
            (
                (random(&mut rng) - 0.5) * 0.8 * speed_env,
                (random(&mut rng) - 0.5) * 0.8 * speed_env,
            )
        };
        let x = one.powi(3) * from.x
            + 3.0 * one.powi(2) * v * c1.x
            + 3.0 * one * v.powi(2) * c2.x
            + v.powi(3) * goal.x
            + tremor.0;
        let y = one.powi(3) * from.y
            + 3.0 * one.powi(2) * v * c1.y
            + 3.0 * one * v.powi(2) * c2.y
            + v.powi(3) * goal.y
            + tremor.1;
        points.push(TimedPoint {
            x,
            y,
            t_ms: (duration as f32 * u).round() as u32,
        });
    }
    if do_overshoot {
        // Damped 4-step minimum-jerk return from overshoot point to exact target.
        for step in 1..=4_u32 {
            let u = step as f32 / 4.0;
            let v = u * u * u * (10.0 + u * (-15.0 + 6.0 * u));
            points.push(TimedPoint {
                x: goal.x + (to.x - goal.x) * v,
                y: goal.y + (to.y - goal.y) * v,
                t_ms: duration + step * 12,
            });
        }
    }
    points
}
