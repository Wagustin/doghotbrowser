use super::tab_park::{list_with_parked, park_background_tabs, unpark_tab};
use crate::driver::{DriverHandle, Tab, TabList};
use serde_json::Value;

pub(super) async fn handle_tabs(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
    guard: &std::sync::Arc<crate::guard::Guard>,
    args: &Value,
) -> Result<String, String> {
    let listed = driver.tabs().await?;
    let op = args["operation"].as_str().unwrap_or("list");
    match op {
        "new" => {
            let url = args["url"].as_str().unwrap_or("about:blank");
            guard.net.check_url_resolved(url).await?;
            let target_id = driver.open_tab(url).await?;
            if let Some(session) = driver.attach_tab(&target_id).await? {
                enable_dialog_events(driver, &session).await;
                let _ = driver.activate_tab(&target_id).await;
                switch_session(driver, browser, &target_id, session).await;
            }
            park_background_tabs(driver, browser, &target_id).await;
            Ok(format!("opened tab {target_id} ({url})"))
        }
        "activate" | "close" => {
            let index = args["id"].as_u64().ok_or("tab id is required")? as usize;
            let live_pages: Vec<&Tab> = listed.pages().collect();
            if index >= live_pages.len() {
                let parked_idx = index - live_pages.len();
                return if op == "activate" {
                    unpark_tab(driver, browser, parked_idx).await
                } else {
                    let mut live = browser.write().await;
                    if parked_idx >= live.parked.len() {
                        return Err("tab not found".into());
                    }
                    live.parked.remove(parked_idx);
                    Ok(format!("tabs close #{index} (parked)"))
                };
            }
            // Chromium exits with its last tab.
            if op == "close" && live_pages.len() == 1 {
                return Err("cannot close the last tab; navigate to about:blank instead".into());
            }
            let target = live_pages[index].id.as_str();
            if op == "activate" {
                driver.activate_tab(target).await?;
                attach_target(driver, browser, target).await;
                park_background_tabs(driver, browser, target).await;
            } else {
                driver.close_tab(target).await?;
                reattach_if_closed(driver, browser, target).await;
            }
            Ok(format!("tabs {op} #{index}"))
        }
        "list" => {
            let parked = browser.read().await.parked.clone();
            Ok(list_with_parked(&listed.listing, &parked).to_string())
        }
        _ => Err("tabs operation must be list, new, activate or close".into()),
    }
}

/// A tab that already shows a dialog may never answer, so do not wait long.
async fn enable_dialog_events(driver: &DriverHandle, session: &str) {
    let enable = driver.enable_events(session);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), enable).await;
}

/// Who opened the tab we are attached to, as `(tab, opener)`.
static OPENER: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// The tab to fall back to when `gone` closed: its opener, else the first page.
fn next_page(tabs: &TabList, gone: &str) -> Option<String> {
    let opener = OPENER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|(tab, _)| tab == gone)
        .map(|(_, opener)| opener);
    tabs.pages()
        .find(|tab| Some(tab.id.as_str()) == opener.as_deref())
        .or_else(|| tabs.pages().next())
        .map(|tab| tab.id.clone())
}

async fn remember_opener(driver: &DriverHandle, target_id: &str) {
    let Ok(tabs) = driver.tabs().await else {
        return;
    };
    let opener = tabs
        .get(target_id)
        .and_then(|tab| tab.opener.clone())
        .map(|opener| (target_id.to_owned(), opener));
    *OPENER.lock().unwrap_or_else(|e| e.into_inner()) = opener;
}

/// If the active target died on its own (a popup calling `window.close`), attach
/// to another page target so actions do not run against a dead session.
pub(super) async fn ensure_active_target(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
) -> Result<(), String> {
    let target_id = browser.read().await.target_id.clone();
    let tabs = driver.tabs().await?;
    if tabs.get(&target_id).is_some() {
        return Ok(());
    }
    let next = match next_page(&tabs, &target_id) {
        Some(id) => id,
        None => driver.open_tab("about:blank").await?,
    };
    attach_target(driver, browser, &next).await;
    let _ = driver.activate_tab(&next).await;
    if browser.read().await.target_id != next {
        return Err(format!("could not reattach to tab {next}"));
    }
    Ok(())
}

async fn reattach_if_closed(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
    closed_target: &str,
) {
    if browser.read().await.target_id != closed_target {
        return;
    }
    let Ok(tabs) = driver.tabs().await else {
        return;
    };
    let Some(next) = tabs.pages().find(|tab| tab.id != closed_target) else {
        return;
    };
    attach_target(driver, browser, &next.id).await;
}

async fn attach_target(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
    target_id: &str,
) {
    if let Ok(Some(session)) = driver.attach_tab(target_id).await {
        enable_dialog_events(driver, &session).await;
        remember_opener(driver, target_id).await;
        switch_session(driver, browser, target_id, session).await;
    }
}

/// Makes a freshly attached tab the active one and lets go of the previous.
pub(super) async fn switch_session(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
    target_id: &str,
    session: String,
) {
    let old_session = {
        let mut live = browser.write().await;
        let old =
            (live.target_id != target_id && !live.session.is_empty()).then(|| live.session.clone());
        live.session = session;
        if live.target_id != target_id {
            live.tab_mark = crate::service::browser::next_tab_mark();
        }
        live.target_id = target_id.to_owned();
        old
    };
    if let Some(old) = old_session {
        driver.detach(&old).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{next_page, Tab, TabList, OPENER};

    #[test]
    fn a_closed_popup_returns_to_its_opener() {
        let page = |id: &str| Tab {
            id: id.into(),
            page: true,
            ..Default::default()
        };
        let tabs = TabList {
            tabs: vec![page("other"), page("opener")],
            ..Default::default()
        };
        *OPENER.lock().unwrap() = Some(("popup".into(), "opener".into()));
        assert_eq!(next_page(&tabs, "popup").as_deref(), Some("opener"));
        assert_eq!(next_page(&tabs, "unrelated").as_deref(), Some("other"));
    }
}
