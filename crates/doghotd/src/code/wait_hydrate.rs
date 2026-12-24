//! Auto-hydration polling after navigation and page-scope fallback helper.
use crate::actions::ViewCache;
use crate::code::select::{self, Locator};
use crate::driver::DriverHandle;
use doghot_proto::{Element, View};
use std::time::Duration;
use tokio::time::{sleep, Instant};

pub(crate) fn is_hydrated(view: &View) -> bool {
    if view.url.is_empty() || view.url == "about:blank" || view.url.starts_with("data:") {
        return true;
    }
    if super::effect::detect_block(view).is_some() {
        return true;
    }
    if view.elements.len() >= 5 {
        return true;
    }
    let text_chars: usize = view.text.iter().map(|t| t.text.chars().count()).sum();
    text_chars >= 60
}

/// Two matching captures of a real page with some content. An empty render
/// (an SPA root before its script runs) never counts as settled.
fn is_stable(prev: &View, cur: &View) -> bool {
    if cur.url.is_empty() || cur.url == "about:blank" {
        return false;
    }
    if cur.elements.is_empty() && cur.text.iter().all(|t| t.text.trim().is_empty()) {
        return false;
    }
    prev.url == cur.url && prev.elements.len() == cur.elements.len() && prev.text == cur.text
}

pub(crate) async fn capture_hydrated(
    cache: &ViewCache,
    driver: &DriverHandle,
    session: &str,
    wait_mode: &str,
    timeout_ms: u64,
) -> Result<View, String> {
    let mut view = cache.capture(driver, session).await?;
    if wait_mode == "none" || is_hydrated(&view) {
        cache.store(view.clone()).await;
        return Ok(view);
    }
    let cap_ms = timeout_ms.clamp(500, 3_500);
    let deadline = Instant::now() + Duration::from_millis(cap_ms);
    let mut prev = view.clone();
    // Settled means unchanged across three captures (about half a second),
    // so a short "Loading" placeholder does not end the wait.
    let mut stable_runs = 0;
    loop {
        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            break;
        }
        sleep(Duration::from_millis(250).min(rem)).await;
        view = cache.capture(driver, session).await?;
        if is_hydrated(&view) {
            sleep(Duration::from_millis(200)).await;
            if let Ok(settled) = cache.capture(driver, session).await {
                view = settled;
            }
            break;
        }
        if is_stable(&prev, &view) {
            stable_runs += 1;
            if stable_runs >= 2 {
                break;
            }
        } else {
            stable_runs = 0;
        }
        prev = view.clone();
    }
    cache.store(view.clone()).await;
    Ok(view)
}

pub(in crate::code) async fn capture_and_resolve(
    cache: &ViewCache,
    driver: &DriverHandle,
    session: &str,
    loc: &Locator,
    strict: bool,
) -> Result<(View, Result<Element, String>), String> {
    let view = cache.capture(driver, session).await?;
    let res = if strict {
        select::resolve_strict(&view, loc).cloned()
    } else {
        select::resolve_one(&view, loc).cloned()
    };
    if res.is_ok() || res.as_ref().is_err_and(|e| e.contains("ambiguous locator")) {
        return Ok((view, res));
    }
    let full = cache.capture_full_page(driver, session).await?;
    let full_res = if strict {
        select::resolve_strict(&full, loc).cloned()
    } else {
        select::resolve_one(&full, loc).cloned()
    };
    if full_res.is_ok()
        || full_res
            .as_ref()
            .is_err_and(|e| e.contains("ambiguous locator"))
    {
        return Ok((full, full_res));
    }
    Ok((view, res))
}

#[cfg(test)]
mod tests {
    use super::*;
    use doghot_proto::{Rect, RestState, TextBlock};

    fn mk_view(url: &str, title: &str, els: usize, text: &str) -> View {
        let elements = (0..els)
            .map(|i| Element {
                id: i as u32 + 1,
                role: "link".into(),
                name: format!("L{i}"),
                rect: Rect::default(),
                states: vec![],
                value: None,
                href: None,
            })
            .collect();
        let text_blocks = if text.is_empty() {
            vec![]
        } else {
            vec![TextBlock {
                x: 0,
                y: 0,
                role: "p".into(),
                text: text.into(),
            }]
        };
        View {
            id: 1,
            timestamp: "".into(),
            url: url.into(),
            title: title.into(),
            screen_width: 1280,
            screen_height: 800,
            state: RestState::Active,
            focus: None,
            scroll_x: 0,
            scroll_y: 0,
            scroll_height: 800,
            tabs: vec![],
            elements,
            text: text_blocks,
            dialog: None,
            pending: None,
        }
    }

    #[test]
    fn detects_js_shell_vs_hydrated_pages() {
        assert!(!is_hydrated(&mk_view(
            "https://www.bank.example/",
            "",
            1,
            ""
        )));
        assert!(is_hydrated(&mk_view("about:blank", "", 0, "")));
        assert!(is_hydrated(&mk_view(
            "https://law.example/",
            "Just a moment...",
            0,
            ""
        )));
        assert!(is_hydrated(&mk_view("https://example.com/", "Ex", 5, "")));
        assert!(is_hydrated(&mk_view(
            "https://example.com/",
            "Ex",
            0,
            "Texto principal suficientemente largo para considerarse ya hidratado."
        )));
    }

    #[test]
    fn matching_captures_settle_small_pages() {
        let a = mk_view("https://example.com/login", "Login", 2, "User");
        let b = mk_view("https://example.com/login", "Login", 2, "User");
        assert!(is_stable(&a, &b));
        let grown = mk_view("https://example.com/login", "Login", 3, "User");
        assert!(!is_stable(&a, &grown));
        let retyped = mk_view("https://example.com/login", "Login", 2, "Pass");
        assert!(!is_stable(&a, &retyped));
        let moved = mk_view("https://example.com/404", "Login", 2, "User");
        assert!(!is_stable(&a, &moved));
        let blank = mk_view("about:blank", "", 0, "");
        assert!(!is_stable(&blank, &blank));
        let empty = mk_view("https://example.com/app", "App", 0, "");
        assert!(!is_stable(&empty, &empty));
    }
}
