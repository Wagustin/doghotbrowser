//! Smart Code Mode actions returning structured Effects with automatic wait/settle.
#[path = "effect_find.rs"]
mod find;
#[path = "effect_tabs.rs"]
mod tabs;

use super::bridge::{run_prim, BridgeEnv};
use super::{popup, select, wait};
use doghot_proto::View;
use serde_json::{json, Value};

pub(in crate::code) use find::run_find;
pub(in crate::code) use tabs::{build_effect, is_vignette_redirect};
pub(crate) use tabs::{detect_block, is_vignette_url, target_title};

fn extract_locator(args: &Value) -> Option<select::Locator> {
    args.get("locator")
        .and_then(select::Locator::from_value)
        .or_else(|| args.get("target").and_then(select::Locator::from_value))
}

pub(in crate::code) async fn browser_pair(
    env: &BridgeEnv,
) -> (crate::driver::DriverHandle, String) {
    let live = env.browser.read().await;
    (live.driver.clone(), live.session.clone())
}

async fn capture_prev(env: &BridgeEnv) -> Option<View> {
    env.cache.get().await
}

fn enrich_err(prev: Option<&View>, err: String) -> String {
    prev.map(|v| select::error_with_context(v, &err))
        .unwrap_or(err)
}

fn target_id_num(raw: &str) -> Option<u32> {
    raw.trim().trim_start_matches('#').parse::<u32>().ok()
}

pub(in crate::code) async fn smart_click(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let (driver, session) = browser_pair(env).await;
    let prev = capture_prev(env).await;
    let prev_url = prev.as_ref().map(|v| v.url.clone()).unwrap_or_default();
    let before_ids = tabs::target_id_set(&driver).await;
    let mut clicked_href: Option<String> = None;
    if let Some(loc) = extract_locator(args) {
        let timeout_ms = args["timeout"].as_u64().unwrap_or(5_000);
        let (found_view, el) =
            wait::wait_actionable(&env.cache, &driver, &session, &loc, timeout_ms, false).await?;
        let el = popup::ensure_in_viewport(env, &found_view, &el, Some(&loc)).await?;
        clicked_href = el.href.clone();
        let mut click_args = args.clone();
        if let Some(o) = click_args.as_object_mut() {
            o.insert("target".into(), json!(format!("#{}", el.id)));
        }
        run_prim(env, "click", &click_args).await?;
    } else {
        let mut click_args = args.clone();
        if let (Some(p), Some(id)) = (
            prev.as_ref(),
            args["target"].as_str().and_then(target_id_num),
        ) {
            if let Some(el) = p.elements.iter().find(|e| e.id == id) {
                let el = popup::ensure_in_viewport(env, p, el, None).await?;
                clicked_href = el.href;
                if let Some(o) = click_args.as_object_mut() {
                    o.insert("target".into(), json!(format!("#{}", el.id)));
                }
            }
        }
        if let Err(err) = run_prim(env, "click", &click_args).await {
            return Err(enrich_err(prev.as_ref(), err));
        }
    }
    let mut next = match wait::wait_settle(&env.cache, &driver, &session, &prev_url, 800).await {
        Ok(view) => view,
        // The click closed its own window, e.g. a login popup: show where it left us.
        Err(error) => {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            crate::actions::ensure_active_tab(&driver, &env.browser).await?;
            let (_, live) = browser_pair(env).await;
            if live == session {
                return Err(error);
            }
            wait::wait_settle(&env.cache, &driver, &live, &prev_url, 800).await?
        }
    };
    let follow = args["followTab"].as_bool().unwrap_or(false);
    let new_tabs =
        tabs::finish_click_tabs(env, &driver, &before_ids, follow, &prev_url, &mut next).await?;
    let recovered =
        popup::recover_vignette(env, &prev_url, clicked_href.as_deref(), &mut next).await?;
    let mut effect = build_effect("click", prev.as_ref(), &next);
    effect["newTabs"] = Value::Array(new_tabs);
    if recovered {
        effect["interstitialDismissed"] = json!(true);
    }
    serde_json::to_string(&effect).map_err(|e| e.to_string())
}

pub(super) async fn smart_fill(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let text = args["text"].as_str().ok_or("text is required")?;
    let (driver, session) = browser_pair(env).await;
    let prev = capture_prev(env).await;
    let prev_url = prev.as_ref().map(|v| v.url.clone()).unwrap_or_default();
    let target = if let Some(loc) = extract_locator(args) {
        let timeout_ms = args["timeout"].as_u64().unwrap_or(5_000);
        let (found_view, el) =
            wait::wait_actionable(&env.cache, &driver, &session, &loc, timeout_ms, true).await?;
        let el = popup::ensure_in_viewport(env, &found_view, &el, Some(&loc)).await?;
        format!("#{}", el.id)
    } else {
        let given = args["target"]
            .as_str()
            .ok_or("target or locator is required")?;
        popup::reveal(env, given).await?
    };
    if let Err(err) = run_prim(env, "click", &json!({"target": target})).await {
        return Err(enrich_err(prev.as_ref(), err));
    }
    let mut type_args = json!({
        "text": text,
        "clear": args["clear"].as_bool().unwrap_or(true),
    });
    if let Some(wpm) = args.get("wpm").and_then(Value::as_u64) {
        type_args["wpm"] = json!(wpm);
    }
    run_prim(env, "type", &type_args).await?;
    let next = wait::wait_settle(&env.cache, &driver, &session, &prev_url, 800).await?;
    serde_json::to_string(&build_effect("fill", prev.as_ref(), &next)).map_err(|e| e.to_string())
}

pub(super) async fn smart_dismiss_cookies(env: &BridgeEnv) -> Result<String, String> {
    popup::dismiss_popups(env).await
}

pub(super) async fn run_wait_for(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let (driver, session) = browser_pair(env).await;
    let raw_cond = args.get("cond").unwrap_or(args);
    let cond = match raw_cond.as_str() {
        Some(s) => json!({"text": s}),
        None => raw_cond.clone(),
    };
    let timeout_ms = args["timeout"].as_u64().unwrap_or(10_000);
    let res = wait::wait_for_cond(&env.cache, &driver, &session, &cond, timeout_ms).await?;
    serde_json::to_string(&res).map_err(|e| e.to_string())
}

pub(super) async fn run_url_title(env: &BridgeEnv, title_only: bool) -> Result<String, String> {
    tabs::fast_url_title(env, title_only).await
}

pub(super) fn run_recipe(tool: &str, args: &Value) -> Result<String, String> {
    let name = args["name"].as_str().unwrap_or("");
    let val = match tool {
        "recipes_list" => json!(super::recipes::list()?),
        "recipes_get" => return super::recipes::get(name),
        "recipes_save" => {
            let code = args["code"].as_str().unwrap_or("");
            let desc = args["desc"].as_str().unwrap_or("");
            super::recipes::save(name, code, desc)?
        }
        _ => super::recipes::delete(name)?,
    };
    serde_json::to_string(&val).map_err(|e| e.to_string())
}
