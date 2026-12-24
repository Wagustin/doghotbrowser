//! Fast tab lookup, new-tab tracking, Effect builder, and block detection.
use super::{browser_pair, run_prim, wait, BridgeEnv};
use crate::driver::{DriverHandle, Tab, TabList};
use doghot_proto::View;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

const LIST_LIMIT: Duration = Duration::from_secs(3);

async fn list_pages(driver: &DriverHandle) -> Vec<Tab> {
    match driver.tabs_within(LIST_LIMIT).await {
        Ok(list) => list.pages().cloned().collect(),
        Err(_) => Vec::new(),
    }
}

/// The tab we drive, or the closest guess when it is gone.
fn current_page<'a>(list: &'a TabList, target_id: &str) -> Option<&'a Tab> {
    list.pages()
        .find(|tab| tab.id == target_id)
        .or_else(|| list.pages().find(|tab| tab.attached))
        .or_else(|| list.pages().next())
}

pub(super) async fn target_id_set(driver: &DriverHandle) -> HashSet<String> {
    list_pages(driver)
        .await
        .into_iter()
        .map(|tab| tab.id)
        .collect()
}

pub(super) async fn finish_click_tabs(
    env: &BridgeEnv,
    driver: &DriverHandle,
    before_ids: &HashSet<String>,
    follow: bool,
    prev_url: &str,
    next: &mut View,
) -> Result<Vec<Value>, String> {
    let new_tabs: Vec<Value> = list_pages(driver)
        .await
        .into_iter()
        .enumerate()
        .filter(|(_, tab)| !before_ids.contains(&tab.id))
        .map(|(idx, tab)| json!({"id": idx, "url": tab.url, "title": tab.title}))
        .collect();
    if follow {
        if let Some(first_idx) = new_tabs.first().and_then(|t| t["id"].as_u64()) {
            let activate = json!({"operation": "activate", "id": first_idx});
            run_prim(env, "tabs", &activate).await?;
            let (new_driver, new_session) = browser_pair(env).await;
            *next = wait::wait_settle(&env.cache, &new_driver, &new_session, prev_url, 800).await?;
        }
    }
    Ok(new_tabs)
}

pub(crate) async fn target_title(driver: &DriverHandle, target_id: &str) -> String {
    let Ok(list) = driver.tabs_within(LIST_LIMIT).await else {
        return String::new();
    };
    current_page(&list, target_id)
        .map(|tab| tab.title.clone())
        .unwrap_or_default()
}

pub(super) async fn fast_url_title(env: &BridgeEnv, title_only: bool) -> Result<String, String> {
    let (driver, target_id) = {
        let live = env.browser.read().await;
        (live.driver.clone(), live.target_id.clone())
    };
    let list = driver.tabs_within(LIST_LIMIT).await?;
    let tab = current_page(&list, &target_id).ok_or("no browser page target")?;
    let field = if title_only { &tab.title } else { &tab.url };
    Ok(field.clone())
}

pub(crate) fn is_vignette_url(url: &str) -> bool {
    url.split_once('#')
        .is_some_and(|(_, frag)| frag.to_ascii_lowercase().contains("google_vignette"))
}

pub(in crate::code) fn is_vignette_redirect(prev: &str, next: &str) -> bool {
    is_vignette_url(next) && prev.split('#').next() == next.split('#').next()
}

pub(crate) fn detect_block(view: &View) -> Option<&'static str> {
    const MARKERS: &[&str] = &[
        "just a moment",
        "attention required",
        "verify you are human",
        "checking your browser",
    ];
    let has_marker = |s: &str| {
        let low = s.to_lowercase();
        MARKERS.iter().any(|m| low.contains(m))
    };
    let hit = has_marker(&view.title)
        || view.dialog.as_deref().is_some_and(has_marker)
        || view.text.iter().any(|t| has_marker(&t.text));
    if hit {
        Some("cloudflare")
    } else if is_vignette_url(&view.url) {
        Some("vignette")
    } else {
        None
    }
}

pub(in crate::code) fn build_effect(action: &str, prev: Option<&View>, next: &View) -> Value {
    let (added, removed) = match prev {
        Some(p) => {
            let diff = doghot_view::delta(p, next);
            let added: Vec<Value> = diff
                .added
                .iter()
                .take(8)
                .map(|e| json!({"id": e.id, "role": e.role, "name": e.name}))
                .collect();
            (added, diff.removed.len())
        }
        None => (Vec::new(), 0),
    };
    let url_changed =
        prev.is_some_and(|p| p.url != next.url && !is_vignette_redirect(&p.url, &next.url));
    json!({
        "ok": true,
        "action": action,
        "url": next.url,
        "urlChanged": url_changed,
        "title": next.title,
        "dialog": next.dialog,
        "blocked": detect_block(next),
        "added": added,
        "removed": removed,
    })
}

#[cfg(test)]
#[path = "effect_tabs_tests.rs"]
mod tests;
