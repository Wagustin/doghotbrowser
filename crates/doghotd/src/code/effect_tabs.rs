//! Fast CDP target lookup, new-tab tracking, Effect builder, and block detection.
use super::{browser_pair, run_prim, wait, BridgeEnv};
use doghot_cdp::CdpClient;
use doghot_proto::View;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

async fn get_target_infos(cdp: &CdpClient) -> Result<Vec<Value>, String> {
    let res = tokio::time::timeout(
        Duration::from_secs(3),
        cdp.call(None, "Target.getTargets", json!({})),
    )
    .await
    .map_err(|_| "Target.getTargets timed out".to_owned())?
    .map_err(|e| e.to_string())?;
    Ok(res["targetInfos"].as_array().cloned().unwrap_or_default())
}

pub(super) async fn list_page_targets(cdp: &CdpClient) -> Vec<(String, String, String)> {
    let Ok(infos) = get_target_infos(cdp).await else {
        return Vec::new();
    };
    infos
        .into_iter()
        .filter(|t| t["type"] == "page")
        .map(|t| {
            (
                t["targetId"].as_str().unwrap_or("").to_owned(),
                t["url"].as_str().unwrap_or("").to_owned(),
                t["title"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

pub(super) async fn target_id_set(cdp: &CdpClient) -> HashSet<String> {
    list_page_targets(cdp)
        .await
        .into_iter()
        .map(|(id, _, _)| id)
        .collect()
}

pub(super) async fn finish_click_tabs(
    env: &BridgeEnv,
    cdp: &CdpClient,
    before_ids: &HashSet<String>,
    follow: bool,
    prev_url: &str,
    next: &mut View,
) -> Result<Vec<Value>, String> {
    let new_tabs: Vec<Value> = list_page_targets(cdp)
        .await
        .into_iter()
        .enumerate()
        .filter(|(_, (tid, _, _))| !before_ids.contains(tid))
        .map(|(idx, (_, url, title))| json!({"id": idx, "url": url, "title": title}))
        .collect();
    if follow {
        if let Some(first_idx) = new_tabs.first().and_then(|t| t["id"].as_u64()) {
            let activate = json!({"operation": "activate", "id": first_idx});
            run_prim(env, "tabs", &activate).await?;
            let (new_cdp, new_session) = browser_pair(env).await;
            *next = wait::wait_settle(&env.cache, &new_cdp, &new_session, prev_url, 800).await?;
        }
    }
    Ok(new_tabs)
}

pub(super) async fn fast_url_title(env: &BridgeEnv, title_only: bool) -> Result<String, String> {
    let (cdp, target_id) = {
        let live = env.browser.read().await;
        (live.cdp.clone(), live.target_id.clone())
    };
    let infos = get_target_infos(&cdp).await?;
    let pages: Vec<&Value> = infos.iter().filter(|t| t["type"] == "page").collect();
    let target = pages
        .iter()
        .copied()
        .find(|t| t["targetId"].as_str() == Some(target_id.as_str()))
        .or_else(|| pages.iter().copied().find(|t| t["attached"] == true))
        .or_else(|| pages.first().copied())
        .ok_or_else(|| "no browser page target".to_owned())?;
    let field = if title_only { "title" } else { "url" };
    Ok(target[field].as_str().unwrap_or("").to_owned())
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
mod tests {
    use super::*;
    use doghot_proto::RestState;

    fn mk_view(url: &str, title: &str) -> View {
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
            elements: vec![],
            text: vec![],
            dialog: None,
            pending: None,
        }
    }

    #[test]
    fn detects_vignette_and_keeps_url_changed_false() {
        let prev = mk_view("https://news.example/", "RPP");
        let vig = mk_view("https://news.example/#google_vignette", "RPP");
        let cf = mk_view("https://law.example/", "Just a moment...");
        assert!(is_vignette_url(&vig.url));
        assert!(is_vignette_redirect(&prev.url, &vig.url));
        assert!(!is_vignette_redirect("https://a.pe/", &vig.url));
        assert_eq!(detect_block(&vig), Some("vignette"));
        assert_eq!(detect_block(&cf), Some("cloudflare"));
        let eff = build_effect("click", Some(&prev), &vig);
        assert_eq!(eff["urlChanged"], false);
        assert_eq!(eff["blocked"], "vignette");
    }
}
