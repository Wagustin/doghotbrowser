//! Popup/modal multi-pass dismissal, offscreen auto-scroll, and `#google_vignette` recovery.
use super::bridge::{run_prim, BridgeEnv};
use super::effect::{
    browser_pair, build_effect, is_vignette_redirect, is_vignette_url, smart_click,
};
use super::{select, wait_hydrate};
use doghot_proto::{Element, View};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::sleep;

pub(in crate::code) async fn ensure_in_viewport(
    env: &BridgeEnv,
    view: &View,
    el: &Element,
    loc: Option<&select::Locator>,
) -> Result<Element, String> {
    let sh = view.screen_height as i32;
    // One seen whole is clicked where it is: a button fixed to an edge does not
    // move, and a needless scroll would void a standing approval every time.
    if sh <= 0 {
        return Ok(el.clone());
    }
    let (driver, session) = browser_pair(env).await;
    let height = el.rect.height as i32;
    let across = el.rect.x + el.rect.width as i32 / 2;
    // Under the browser's toolbar is not in view either.
    if el.rect.y >= 0
        && el.rect.y + height <= sh
        && !driver.above_page(&session, across, el.rect.y).await
    {
        return Ok(el.clone());
    }
    // One taller than the screen is centred, so that its middle can be reached.
    let delta_y = if height > sh {
        el.rect.y + height / 2 - sh / 2
    } else {
        el.rect.y - sh / 3
    };
    env.display
        .move_to(el.rect.x + (el.rect.width as i32 / 2), sh / 2);
    run_prim(env, "scroll", &json!({"dy": delta_y, "dx": 0})).await?;
    // The scroll is animated: the element is where it is seen twice in a row.
    let mut resolved: Option<Element> = None;
    for _ in 0..10 {
        sleep(Duration::from_millis(150)).await;
        let fresh = env.cache.capture(&driver, &session).await?;
        let now = fresh
            .elements
            .iter()
            .find(|e| e.id == el.id)
            .cloned()
            .or_else(|| loc.and_then(|l| select::resolve_one(&fresh, l).ok().cloned()));
        env.cache.store(fresh).await;
        let still = matches!((&resolved, &now), (Some(a), Some(b)) if a.rect == b.rect);
        resolved = now;
        if still {
            break;
        }
    }
    let found = resolved.unwrap_or_else(|| el.clone());
    let middle = found.rect.y + found.rect.height as i32 / 2;
    let across = found.rect.x + found.rect.width as i32 / 2;
    if !(0..sh).contains(&middle) || driver.above_page(&session, across, middle).await {
        return Err("the element is still outside the visible page after scrolling".into());
    }
    Ok(found)
}

/// The element an id names, or `None` for a point written as `x,y`.
fn element_id(target: &str) -> Option<u32> {
    target.trim().trim_start_matches('#').parse().ok()
}

/// Scrolls to the element `target` names, so the pointer can reach it.
pub(in crate::code) async fn reveal(env: &BridgeEnv, target: &str) -> Result<String, String> {
    let Some(id) = element_id(target) else {
        return Ok(target.to_owned());
    };
    let (driver, session) = browser_pair(env).await;
    let view = env.cache.capture_full_page(&driver, &session).await?;
    env.cache.store(view.clone()).await;
    let el = view
        .elements
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| format!("element #{id} is no longer on the page; call view() again"))?;
    let el = ensure_in_viewport(env, &view, el, None).await?;
    Ok(format!("#{}", el.id))
}

pub(in crate::code) async fn fill_secret(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let mut args = args.clone();
    if let Some(target) = args["target"].as_str().filter(|t| !t.trim().is_empty()) {
        args["target"] = json!(reveal(env, target).await?);
    }
    run_prim(env, "secrets", &args).await
}

pub(in crate::code) async fn recover_vignette(
    env: &BridgeEnv,
    prev_url: &str,
    clicked_href: Option<&str>,
    next: &mut View,
) -> Result<bool, String> {
    if !is_vignette_redirect(prev_url, &next.url) {
        return Ok(false);
    }
    let (driver, session) = browser_pair(env).await;
    let _ = run_prim(env, "key", &json!({"combo": "Escape"})).await;
    sleep(Duration::from_millis(250)).await;
    *next = env.cache.capture(&driver, &session).await?;
    if is_vignette_url(&next.url) {
        if let Some(id) = select::find_cookie_accept(next).map(|e| e.id) {
            env.cache.store(next.clone()).await;
            let _ = run_prim(env, "click", &json!({"target": format!("#{id}")})).await;
            sleep(Duration::from_millis(350)).await;
            *next = env.cache.capture(&driver, &session).await?;
        }
    }
    if is_vignette_url(&next.url) {
        if let Some(href) =
            clicked_href.filter(|h| h.starts_with("http://") || h.starts_with("https://"))
        {
            env.guard.net.check_url_resolved(href).await?;
            driver.navigate(&session, href, "load", 15_000).await?;
            *next = wait_hydrate::capture_hydrated(&env.cache, &driver, &session, "load", 3_500)
                .await?;
        }
    }
    env.cache.store(next.clone()).await;
    Ok(!is_vignette_url(&next.url))
}

pub(in crate::code) async fn dismiss_popups(env: &BridgeEnv) -> Result<String, String> {
    let (driver, session) = browser_pair(env).await;
    let mut last_val: Option<Value> = None;
    let mut count = 0u32;
    for _ in 0..2 {
        let view = env.cache.capture(&driver, &session).await?;
        let accept_id = select::find_cookie_accept(&view).map(|el| el.id);
        let has_modal = view.dialog.is_some() || is_vignette_url(&view.url);
        env.cache.store(view.clone()).await;
        if let Some(id) = accept_id {
            let raw = smart_click(env, &json!({"target": format!("#{id}")})).await?;
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                last_val = Some(v);
            }
            count += 1;
            continue;
        }
        if count == 0 && has_modal {
            let _ = run_prim(env, "key", &json!({"combo": "Escape"})).await;
            sleep(Duration::from_millis(300)).await;
            let after = env.cache.capture(&driver, &session).await?;
            let changed = after.dialog != view.dialog
                || !is_vignette_url(&after.url)
                || after.elements.len() != view.elements.len();
            env.cache.store(after.clone()).await;
            if changed {
                let mut eff = build_effect("dismissCookies", Some(&view), &after);
                eff["dismissed"] = json!(true);
                eff["count"] = json!(1);
                eff["method"] = json!("escape");
                return serde_json::to_string(&eff).map_err(|e| e.to_string());
            }
        }
        break;
    }
    let Some(mut val) = last_val else {
        return Ok(r#"{"dismissed":false,"count":0}"#.into());
    };
    if let Some(o) = val.as_object_mut() {
        o.insert("dismissed".into(), json!(true));
        o.insert("count".into(), json!(count));
    }
    serde_json::to_string(&val).map_err(|e| e.to_string())
}
