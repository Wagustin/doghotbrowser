use super::tab_park::{list_with_parked, park_background_tabs, should_park_url, unpark_tab};
use crate::driver::{DriverHandle, Tab, TabList};
use serde_json::{json, Value};
use std::time::Duration;

/// Tabs kept open at once unless `DOGHOT_MAX_TABS` says otherwise.
const DEFAULT_MAX_TABS: usize = 6;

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
            if driver.keeps_tabs() {
                let open = listed.pages().filter(|t| should_park_url(&t.url)).count();
                check_room(driver, open).await?;
            }
            let target_id = driver.open_tab(url).await?;
            if let Some(session) = driver.attach_tab(&target_id).await? {
                enable_dialog_events(driver, &session).await;
                let _ = driver.activate_tab(&target_id).await;
                switch_session(driver, browser, &target_id, session).await;
            }
            if !driver.keeps_tabs() {
                park_background_tabs(driver, browser, &target_id).await;
                return Ok(format!(
                    "opened tab {target_id} ({url}); the other tabs were closed and saved as links"
                ));
            }
            // So that the next one counts this one.
            if !url.starts_with("about:") {
                await_address(driver, &target_id).await;
            }
            let open = driver.tabs().await.map_or(1, |tabs| tabs.pages().count());
            Ok(format!(
                "opened tab {target_id} ({url}); {open} tabs open, all stay open"
            ))
        }
        "activate" | "close" => {
            let live_pages: Vec<&Tab> = listed.pages().collect();
            let index = tab_index(&live_pages, &args["id"])?;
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
                if !driver.keeps_tabs() {
                    park_background_tabs(driver, browser, target).await;
                }
            } else {
                driver.close_tab(target).await?;
                reattach_if_closed(driver, browser, target).await;
            }
            Ok(format!("tabs {op} #{index}"))
        }
        "list" => {
            let parked = browser.read().await.parked.clone();
            let mut all = list_with_parked(&listed.listing, &parked);
            let active = browser.read().await.target_id.clone();
            for tab in all["targetInfos"].as_array_mut().into_iter().flatten() {
                if tab["targetId"] == active.as_str() {
                    tab["active"] = json!(true);
                }
            }
            Ok(all.to_string())
        }
        _ => Err("tabs operation must be list, new, activate or close".into()),
    }
}

/// The position `id` names: an index, a `targetId`, or `parked-N`.
fn tab_index(live: &[&Tab], id: &Value) -> Result<usize, String> {
    if let Some(index) = id.as_u64() {
        return Ok(index as usize);
    }
    let name = id.as_str().ok_or("tab id is required")?;
    if let Some(index) = name
        .strip_prefix("parked-")
        .and_then(|n| n.parse::<usize>().ok())
    {
        return Ok(live.len() + index);
    }
    live.iter()
        .position(|tab| tab.id == name)
        .ok_or_else(|| format!("no tab is called {name}; see doghot.tabs.list()"))
}

fn max_tabs() -> usize {
    std::env::var("DOGHOT_MAX_TABS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|n| (1..=12).contains(n))
        .unwrap_or(DEFAULT_MAX_TABS)
}

/// Why one more tab cannot be opened. Nothing is ever closed to make room.
fn tab_room(open: usize, max: usize, memory: Option<(u64, u64)>) -> Result<(), String> {
    const KEEP: &str = "nothing was opened or closed. Close one you no longer need with \
                        doghot.tabs.close(targetId)";
    if open >= max {
        return Err(format!("{open} tabs are open (max {max}); {KEEP}"));
    }
    match memory {
        Some((used, limit)) if open > 0 && used.saturating_mul(100) > limit.saturating_mul(85) => {
            Err(format!(
                "memory is almost full ({} of {} MB) with {open} tabs open; {KEEP}",
                used >> 20,
                limit >> 20
            ))
        }
        _ => Ok(()),
    }
}

async fn check_room(driver: &DriverHandle, open: usize) -> Result<(), String> {
    let max = max_tabs();
    if tab_room(open, max, crate::meminfo::memory_used()).is_ok() {
        return Ok(());
    }
    let _ = driver.relieve_memory().await;
    tab_room(open, max, crate::meminfo::memory_used())
}

/// A new tab has no address for a moment.
async fn await_address(driver: &DriverHandle, target_id: &str) {
    for _ in 0..30 {
        let blank = driver.tabs().await.is_ok_and(|tabs| {
            tabs.get(target_id)
                .is_some_and(|tab| !should_park_url(&tab.url))
        });
        if !blank {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The address of the tab the agent works on.
pub(crate) async fn active_url(browser: &crate::service::browser::BrowserHandle) -> Option<String> {
    let (driver, target_id) = {
        let live = browser.read().await;
        (live.driver.clone(), live.target_id.clone())
    };
    let tabs = driver.tabs_within(Duration::from_secs(3)).await.ok()?;
    let url = tabs.get(&target_id)?.url.clone();
    should_park_url(&url).then_some(url)
}

/// Goes back to the tab showing `url` once a restored browser has it again, and
/// in any case leaves the tab the agent is on in front.
pub(crate) async fn return_to(browser: &crate::service::browser::BrowserHandle, url: Option<&str>) {
    let driver = browser.read().await.driver.clone();
    if !driver.keeps_tabs() {
        return;
    }
    for _ in 0..25 {
        let Some(url) = url else {
            break;
        };
        if let Ok(tabs) = driver.tabs().await {
            if let Some(tab) = tabs.pages().find(|tab| tab.url == url) {
                let _ = driver.activate_tab(&tab.id).await;
                attach_target(&driver, browser, &tab.id).await;
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let current = browser.read().await.target_id.clone();
    let _ = driver.activate_tab(&current).await;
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
    // Chromium picks what to show next on its own; it must be the one we read.
    let _ = driver.activate_tab(&next.id).await;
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
    use super::{next_page, tab_index, tab_room, Tab, TabList, OPENER};
    use serde_json::json;

    #[test]
    fn a_tab_is_named_by_position_or_target() {
        let tab = |id: &str| Tab {
            id: id.into(),
            ..Default::default()
        };
        let (a, b) = (tab("a"), tab("b"));
        let live = [&a, &b];
        assert_eq!(tab_index(&live, &json!(1)), Ok(1));
        assert_eq!(tab_index(&live, &json!("b")), Ok(1));
        assert_eq!(tab_index(&live, &json!("parked-0")), Ok(2));
        assert!(tab_index(&live, &json!("zz")).is_err());
        assert!(tab_index(&live, &json!(null)).is_err());
    }

    #[test]
    fn a_full_browser_refuses_and_closes_nothing() {
        let mb = 1 << 20;
        assert!(tab_room(5, 6, None).is_ok());
        assert!(tab_room(6, 6, None).unwrap_err().contains("max 6"));
        assert!(tab_room(2, 6, Some((900 * mb, 1000 * mb))).is_err());
        assert!(tab_room(2, 6, Some((500 * mb, 1000 * mb))).is_ok());
        assert!(tab_room(0, 6, Some((900 * mb, 1000 * mb))).is_ok());
    }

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
