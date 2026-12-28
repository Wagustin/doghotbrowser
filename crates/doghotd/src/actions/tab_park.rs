use super::tabs::switch_session;
use crate::driver::{DriverHandle, Tab, TabList};
use crate::service::browser::{BrowserHandle, ParkedTab};
use serde_json::{json, Value};
use std::collections::HashSet;

const MAX_PARKED: usize = 32;

pub(super) async fn park_background_tabs(
    driver: &DriverHandle,
    browser: &BrowserHandle,
    active_id: &str,
) {
    let Ok(list) = driver.tabs().await else {
        return;
    };
    let keep = keep_ids(&list, active_id);
    let bg: Vec<Tab> = list
        .pages()
        .filter(|tab| !keep.contains(&tab.id))
        .cloned()
        .collect();
    if bg.is_empty() {
        return;
    }
    let mut parked_any = false;
    for Tab { id, title, url, .. } in bg {
        if should_park_url(&url) {
            let mut live = browser.write().await;
            if !live.parked.iter().any(|p| p.url == url) {
                if live.parked.len() >= MAX_PARKED {
                    live.parked.remove(0);
                }
                live.parked.push(ParkedTab { title, url });
            }
        }
        let _ = driver.close_tab(&id).await;
        parked_any = true;
    }
    if parked_any {
        let _ = driver.relieve_memory().await;
    }
}

pub(super) async fn unpark_tab(
    driver: &DriverHandle,
    browser: &BrowserHandle,
    parked_idx: usize,
) -> Result<String, String> {
    let tab = browser.read().await.parked.get(parked_idx).cloned();
    let tab = tab.ok_or("tab not found")?;
    let target_id = driver.open_tab(&tab.url).await?;
    if let Some(session) = driver.attach_tab(&target_id).await? {
        let _ = driver.activate_tab(&target_id).await;
        switch_session(driver, browser, &target_id, session).await;
    }
    // Forgotten only now that it is open again.
    browser.write().await.parked.retain(|p| p.url != tab.url);
    if !driver.keeps_tabs() {
        park_background_tabs(driver, browser, &target_id).await;
    }
    Ok(format!("unparked tab ({})", tab.url))
}

pub(super) fn list_with_parked(targets: &Value, parked: &[ParkedTab]) -> Value {
    let mut out = targets.clone();
    if let Some(arr) = out["targetInfos"].as_array_mut() {
        for (i, p) in parked.iter().enumerate() {
            arr.push(json!({
                "targetId": format!("parked-{i}"),
                "type": "page",
                "title": p.title,
                "url": p.url,
                "attached": false,
                "parked": true
            }));
        }
    }
    out["parkedTabs"] = serde_json::to_value(parked).unwrap_or_else(|_| json!([]));
    out
}

/// Tabs that must stay open: the active one, the chain of tabs that opened it (popups talk to
/// `window.opener`) and the popups it has open itself.
fn keep_ids(list: &TabList, active_id: &str) -> HashSet<String> {
    let mut keep = HashSet::from([active_id.to_owned()]);
    let mut current = active_id;
    while let Some(opener) = list.get(current).and_then(|tab| tab.opener.as_deref()) {
        if !keep.insert(opener.to_owned()) {
            break;
        }
        current = opener;
    }
    for tab in &list.tabs {
        if tab.opener.as_deref() == Some(active_id) {
            keep.insert(tab.id.clone());
        }
    }
    keep
}

pub(super) fn should_park_url(url: &str) -> bool {
    !url.is_empty() && !url.starts_with("about:") && !url.starts_with("chrome://")
}

#[cfg(test)]
mod tests {
    use super::{keep_ids, Tab, TabList};

    #[test]
    fn popups_keep_their_openers_and_the_rest_is_parked() {
        let tab = |id: &str, opener: Option<&str>| Tab {
            id: id.into(),
            opener: opener.map(str::to_owned),
            ..Default::default()
        };
        let list = TabList {
            tabs: vec![
                tab("root", None),
                tab("popup", Some("root")),
                tab("nested", Some("popup")),
                tab("other", None),
            ],
            ..Default::default()
        };
        let from_nested = keep_ids(&list, "nested");
        assert!(from_nested.contains("root") && from_nested.contains("popup"));
        assert!(!from_nested.contains("other"));
        assert!(keep_ids(&list, "root").contains("popup"));
        assert_eq!(keep_ids(&list, "other").len(), 1);
    }
}
