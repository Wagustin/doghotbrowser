//! Popup/modal multi-pass dismissal, offscreen auto-scroll, and `#google_vignette` recovery.
use super::bridge::{run_prim, BridgeEnv};
use super::effect::{
    browser_pair, build_effect, is_vignette_redirect, is_vignette_url, smart_click,
};
use super::{select, wait, wait_hydrate};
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
    if sh <= 0 || (el.rect.y >= 16 && el.rect.y + el.rect.height as i32 <= sh - 16) {
        return Ok(el.clone());
    }
    let delta_y = el.rect.y - (sh / 3);
    let (cdp, session) = browser_pair(env).await;
    let _ = cdp
        .call(
            Some(&session),
            "Runtime.evaluate",
            json!({"expression": format!("window.scrollBy(0, {delta_y})"), "returnByValue": true}),
        )
        .await;
    sleep(Duration::from_millis(150)).await;
    let fresh = env.cache.capture(&cdp, &session).await?;
    let resolved = fresh
        .elements
        .iter()
        .find(|e| e.id == el.id)
        .cloned()
        .or_else(|| loc.and_then(|l| select::resolve_one(&fresh, l).ok().cloned()));
    env.cache.store(fresh).await;
    Ok(resolved.unwrap_or_else(|| el.clone()))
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
    let (cdp, session) = browser_pair(env).await;
    let _ = run_prim(env, "key", &json!({"combo": "Escape"})).await;
    sleep(Duration::from_millis(250)).await;
    *next = env.cache.capture(&cdp, &session).await?;
    if is_vignette_url(&next.url) {
        if let Some(id) = select::find_cookie_accept(next).map(|e| e.id) {
            env.cache.store(next.clone()).await;
            let _ = run_prim(env, "click", &json!({"target": format!("#{id}")})).await;
            sleep(Duration::from_millis(350)).await;
            *next = env.cache.capture(&cdp, &session).await?;
        }
    }
    if is_vignette_url(&next.url) {
        if let Some(href) =
            clicked_href.filter(|h| h.starts_with("http://") || h.starts_with("https://"))
        {
            env.guard.net.check_url(href)?;
            wait::navigate_and_wait(&cdp, &session, href, "load", 15_000).await?;
            *next =
                wait_hydrate::capture_hydrated(&env.cache, &cdp, &session, "load", 3_500).await?;
        }
    }
    env.cache.store(next.clone()).await;
    Ok(!is_vignette_url(&next.url))
}

pub(in crate::code) async fn dismiss_popups(env: &BridgeEnv) -> Result<String, String> {
    let (cdp, session) = browser_pair(env).await;
    let mut last_val: Option<Value> = None;
    let mut count = 0u32;
    for _ in 0..2 {
        let view = env.cache.capture(&cdp, &session).await?;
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
            let after = env.cache.capture(&cdp, &session).await?;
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
