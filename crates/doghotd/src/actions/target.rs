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
    Ok(Some((
        x.trim().parse().map_err(|_| "invalid x coordinate")?,
        y.trim().parse().map_err(|_| "invalid y coordinate")?,
    )))
}

pub(super) fn parse_id(target: &str) -> Result<u32, String> {
    target
        .trim()
        .trim_start_matches('#')
        .parse::<u32>()
        .map_err(|_| "target must be #id or x,y".into())
}

pub(super) fn lookup_element(view: &View, id: u32) -> Option<(i32, i32, String)> {
    let el = view.elements.iter().find(|e| e.id == id)?;
    Some((
        el.rect.x + el.rect.width as i32 / 2,
        el.rect.y + el.rect.height as i32 / 2,
        format!("#{} {} {:?}", el.id, el.role, el.name),
    ))
}
