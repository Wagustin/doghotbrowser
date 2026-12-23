//! Event-driven navigation waits and server-side DOM polling loops.
use crate::actions::ViewCache;
use crate::code::select::{self, Locator};
use doghot_cdp::CdpClient;
use doghot_proto::{Element, View};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{sleep, timeout, Instant};

pub async fn navigate_and_wait(
    cdp: &CdpClient,
    session: &str,
    url: &str,
    wait_mode: &str,
    timeout_ms: u64,
) -> Result<u64, String> {
    let t0 = Instant::now();
    let mut events = cdp.events();
    let _ = cdp.call(Some(session), "Page.enable", json!({})).await;
    let limit = if timeout_ms == 0 { 15_000 } else { timeout_ms }.clamp(500, 30_000);
    let reply = timeout(
        Duration::from_millis(limit),
        cdp.call(Some(session), "Page.navigate", json!({"url": url})),
    )
    .await
    .map_err(|_| match crate::actions::dialog::open(session) {
        Some(dialog) => dialog.note(),
        None => format!("navigate timed out after {limit} ms for {url}"),
    })?
    .map_err(|e| e.to_string())?;
    // Downloads report ERR_ABORTED and are not failures.
    if let Some(error) = reply.get("errorText").and_then(Value::as_str) {
        if !error.is_empty() && error != "net::ERR_ABORTED" {
            return Err(format!("navigate failed: {error} for {url}"));
        }
    }
    let main_frame = reply
        .get("frameId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if wait_mode != "none" {
        let ms = if timeout_ms == 0 { 15_000 } else { timeout_ms }.clamp(500, 30_000);
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            match timeout(rem, events.recv()).await {
                Ok(Ok(ev)) => {
                    if ev.session.as_deref() != Some(session) {
                        continue;
                    }
                    let main_stopped = ev.method == "Page.frameStoppedLoading"
                        && main_frame
                            .as_deref()
                            .is_none_or(|id| ev.params["frameId"].as_str() == Some(id));
                    if ev.method == "Page.loadEventFired" || main_stopped {
                        break;
                    }
                }
                Ok(Err(RecvError::Lagged(_))) => continue,
                Ok(Err(RecvError::Closed)) | Err(_) => break,
            }
        }
        sleep(Duration::from_millis(150)).await;
    }
    Ok(t0.elapsed().as_millis() as u64)
}

pub async fn wait_settle(
    cache: &ViewCache,
    cdp: &CdpClient,
    session: &str,
    prev_url: &str,
    max_ms: u64,
) -> Result<View, String> {
    let deadline = Instant::now() + Duration::from_millis(max_ms);
    sleep(Duration::from_millis(120)).await;
    let mut cur = cache.capture(cdp, session).await?;
    if max_ms <= 120 {
        cache.store(cur.clone()).await;
        return Ok(cur);
    }
    let mut prev_sig = (cur.url.clone(), cur.elements.len());
    let _ = prev_url;
    for _ in 0..3 {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        sleep(Duration::from_millis(150).min(rem)).await;
        cur = cache.capture(cdp, session).await?;
        let sig = (cur.url.clone(), cur.elements.len());
        if sig == prev_sig {
            break;
        }
        prev_sig = sig;
    }
    cache.store(cur.clone()).await;
    Ok(cur)
}

pub async fn wait_actionable(
    cache: &ViewCache,
    cdp: &CdpClient,
    session: &str,
    loc: &Locator,
    timeout_ms: u64,
    strict: bool,
) -> Result<(View, Element), String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.clamp(200, 30_000));
    let mut prev: Option<(u32, i32, i32, Instant)> = None;
    loop {
        let (view, resolved) =
            super::wait_hydrate::capture_and_resolve(cache, cdp, session, loc, strict).await?;
        let now = Instant::now();
        if strict
            && resolved
                .as_ref()
                .is_err_and(|e| e.contains("ambiguous locator"))
        {
            return Err(resolved.unwrap_err());
        }
        prev = match resolved
            .ok()
            .filter(|e| e.rect.width > 0 && e.rect.height > 0)
        {
            Some(el) => {
                let pos = (el.id, el.rect.x, el.rect.y);
                if let Some((pid, px, py, pt)) = prev {
                    if (pid, px, py) == pos
                        && now.saturating_duration_since(pt) >= Duration::from_millis(80)
                    {
                        cache.store(view.clone()).await;
                        return Ok((view, el));
                    }
                }
                Some((pos.0, pos.1, pos.2, now))
            }
            None => None,
        };
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(select::error_with_context(
                &view,
                "wait timeout: element not actionable",
            ));
        }
        sleep(Duration::from_millis(120).min(rem)).await;
    }
}

pub async fn wait_for_cond(
    cache: &ViewCache,
    cdp: &CdpClient,
    session: &str,
    cond: &Value,
    timeout_ms: u64,
) -> Result<Value, String> {
    let url_inc = cond["urlIncludes"].as_str().filter(|s| !s.is_empty());
    let gone_loc = cond.get("gone").and_then(Locator::from_value);
    let target_loc = Locator::from_value(cond);
    let text_needle = (cond["role"].as_str().is_none() && cond["name"].as_str().is_none())
        .then(|| cond["text"].as_str().map(str::to_lowercase))
        .flatten();
    if url_inc.is_none() && gone_loc.is_none() && target_loc.is_none() {
        return Err("waitFor requires urlIncludes, gone, role, name, or text".into());
    }
    let ms = if timeout_ms == 0 { 10_000 } else { timeout_ms }.clamp(200, 30_000);
    let deadline = Instant::now() + Duration::from_millis(ms);
    loop {
        let view = cache.capture(cdp, session).await?;
        if url_inc.is_some_and(|sub| view.url.contains(sub)) {
            let url = view.url.clone();
            cache.store(view).await;
            return Ok(json!({"matched": "url", "url": url}));
        }
        if gone_loc
            .as_ref()
            .is_some_and(|loc| select::match_all(&view, loc).is_empty())
        {
            let url = view.url.clone();
            cache.store(view).await;
            return Ok(json!({"matched": "gone", "url": url}));
        }
        if let Some(ref loc) = target_loc {
            if let Ok(el) = select::resolve_one(&view, loc) {
                let out = json!({"matched": "element", "element": {
                    "id": el.id, "role": el.role, "name": el.name,
                    "x": el.rect.x, "y": el.rect.y, "w": el.rect.width, "h": el.rect.height,
                }});
                cache.store(view).await;
                return Ok(out);
            }
            if let Some(tb) = text_needle
                .as_deref()
                .and_then(|q| view.text.iter().find(|t| t.text.to_lowercase().contains(q)))
            {
                let out = json!({"matched": "text", "text": tb.text, "role": tb.role});
                cache.store(view).await;
                return Ok(out);
            }
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(select::error_with_context(&view, "waitFor timed out"));
        }
        sleep(Duration::from_millis(150).min(rem)).await;
    }
}
