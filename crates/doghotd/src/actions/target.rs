use doghot_proto::View;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SEED_COUNTER: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64;
    let seq = SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1
}

pub(super) fn parse_xy(target: &str) -> Result<Option<(i32, i32)>, String> {
    let Some((x, y)) = target.split_once(',') else {
        return Ok(None);
    };
    // X11 takes 16 bits; more would wrap around to another point.
    let number = |text: &str| text.trim().parse::<i16>().map(i32::from);
    Ok(Some((
        number(x).map_err(|_| "invalid x coordinate")?,
        number(y).map_err(|_| "invalid y coordinate")?,
    )))
}

pub(super) fn parse_id(target: &str) -> Result<u32, String> {
    target
        .trim()
        .trim_start_matches('#')
        .parse::<u32>()
        .map_err(|_| "target must be #id or x,y".into())
}

pub(super) fn lookup_element(view: &View, id: u32) -> Option<(i32, i32, f32, String)> {
    let el = view.elements.iter().find(|e| e.id == id)?;
    let w = el.rect.width as i32;
    let h = el.rect.height as i32;
    // Land naturally inside the central 40% of larger targets instead of exact center.
    let (ox, oy) = if w >= 16 && h >= 16 {
        let s = next_seed();
        let rx = ((s & 0xFFFF) as f32 / 65535.0) - 0.5;
        let ry = (((s >> 16) & 0xFFFF) as f32 / 65535.0) - 0.5;
        let dx = (rx * w as f32 * 0.4).round() as i32;
        let dy = (ry * h as f32 * 0.4).round() as i32;
        (
            dx.clamp(-(w / 2 - 3), w / 2 - 3),
            dy.clamp(-(h / 2 - 3), h / 2 - 3),
        )
    } else {
        (0, 0)
    };
    let middle = el.rect.y + h / 2;
    let screen = view.screen_height as i32;
    // The scatter must not carry a point that is on the screen off it.
    let y = if (0..screen).contains(&middle) {
        (middle + oy).clamp(0, screen - 1)
    } else {
        middle + oy
    };
    Some((
        el.rect.x + w / 2 + ox,
        y,
        el.rect.width.max(8) as f32,
        format!("#{} {} {:?}", el.id, el.role, el.name),
    ))
}
