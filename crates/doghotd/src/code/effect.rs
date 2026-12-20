//! Smart Code Mode actions returning structured Effects with automatic wait/settle.
use super::bridge::{run_prim, BridgeEnv};
use super::{select, wait};
use doghot_proto::{Element, View};
use serde_json::{json, Value};

pub(super) fn build_effect(action: &str, prev: Option<&View>, next: &View) -> Value {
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
    json!({
        "ok": true,
        "action": action,
        "url": next.url,
        "urlChanged": prev.is_some_and(|p| p.url != next.url),
        "title": next.title,
        "dialog": next.dialog,
        "added": added,
        "removed": removed,
    })
}

fn extract_locator(args: &Value) -> Option<select::Locator> {
    args.get("locator")
        .and_then(select::Locator::from_value)
        .or_else(|| args.get("target").and_then(select::Locator::from_value))
}

fn el_json(el: &Element) -> Value {
    let mut o = json!({
        "id": el.id, "role": el.role, "name": el.name,
        "x": el.rect.x, "y": el.rect.y, "w": el.rect.width, "h": el.rect.height,
    });
    if let Some(v) = &el.value {
        o["value"] = json!(v);
    }
    o
}

async fn browser_pair(env: &BridgeEnv) -> (doghot_cdp::CdpClient, String) {
    let live = env.browser.read().await;
    (live.cdp.clone(), live.session.clone())
}

async fn capture_prev(env: &BridgeEnv) -> Option<View> {
    env.cache.get().await
}

fn enrich_err(prev: Option<&View>, err: String) -> String {
    prev.map(|v| select::error_with_context(v, &err))
        .unwrap_or(err)
}

pub(super) async fn smart_click(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let (cdp, session) = browser_pair(env).await;
    let prev = capture_prev(env).await;
    let prev_url = prev.as_ref().map(|v| v.url.clone()).unwrap_or_default();
    if let Some(loc) = extract_locator(args) {
        let timeout_ms = args["timeout"].as_u64().unwrap_or(5_000);
        let (_view, el) =
            wait::wait_actionable(&env.cache, &cdp, &session, &loc, timeout_ms, false).await?;
        let mut click_args = args.clone();
        if let Some(o) = click_args.as_object_mut() {
            o.insert("target".into(), json!(format!("#{}", el.id)));
        }
        run_prim(env, "click", &click_args).await?;
    } else if let Err(err) = run_prim(env, "click", args).await {
        return Err(enrich_err(prev.as_ref(), err));
    }
    let next = wait::wait_settle(&env.cache, &cdp, &session, &prev_url, 800).await?;
    serde_json::to_string(&build_effect("click", prev.as_ref(), &next)).map_err(|e| e.to_string())
}

pub(super) async fn smart_fill(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let text = args["text"].as_str().ok_or("text is required")?;
    let (cdp, session) = browser_pair(env).await;
    let prev = capture_prev(env).await;
    let prev_url = prev.as_ref().map(|v| v.url.clone()).unwrap_or_default();
    let target = if let Some(loc) = extract_locator(args) {
        let timeout_ms = args["timeout"].as_u64().unwrap_or(5_000);
        let (_view, el) =
            wait::wait_actionable(&env.cache, &cdp, &session, &loc, timeout_ms, true).await?;
        format!("#{}", el.id)
    } else {
        args["target"]
            .as_str()
            .ok_or("target or locator is required")?
            .to_owned()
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
    let next = wait::wait_settle(&env.cache, &cdp, &session, &prev_url, 800).await?;
    serde_json::to_string(&build_effect("fill", prev.as_ref(), &next)).map_err(|e| e.to_string())
}

pub(super) async fn smart_dismiss_cookies(env: &BridgeEnv) -> Result<String, String> {
    let (cdp, session) = browser_pair(env).await;
    let view = env.cache.capture(&cdp, &session).await?;
    let accept_id = select::find_cookie_accept(&view).map(|el| el.id);
    env.cache.store(view).await;
    let Some(id) = accept_id else {
        return Ok(r#"{"dismissed":false}"#.into());
    };
    let raw = smart_click(env, &json!({"target": format!("#{id}")})).await?;
    let mut val: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if let Some(o) = val.as_object_mut() {
        o.insert("dismissed".into(), json!(true));
    }
    serde_json::to_string(&val).map_err(|e| e.to_string())
}

pub(super) async fn run_find(env: &BridgeEnv, args: &Value, all: bool) -> Result<String, String> {
    let loc = args
        .get("locator")
        .and_then(select::Locator::from_value)
        .or_else(|| select::Locator::from_value(args))
        .ok_or("locator requires role, name, or text")?;
    let (cdp, session) = browser_pair(env).await;
    let view = env.cache.capture(&cdp, &session).await?;
    env.cache.store(view.clone()).await;
    let out = if all {
        Value::Array(
            select::match_all(&view, &loc)
                .into_iter()
                .map(el_json)
                .collect(),
        )
    } else {
        el_json(select::resolve_one(&view, &loc)?)
    };
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

pub(super) async fn run_wait_for(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let (cdp, session) = browser_pair(env).await;
    let raw_cond = args.get("cond").unwrap_or(args);
    let cond = match raw_cond.as_str() {
        Some(s) => json!({"text": s}),
        None => raw_cond.clone(),
    };
    let timeout_ms = args["timeout"].as_u64().unwrap_or(10_000);
    let res = wait::wait_for_cond(&env.cache, &cdp, &session, &cond, timeout_ms).await?;
    serde_json::to_string(&res).map_err(|e| e.to_string())
}

pub(super) async fn run_url_title(env: &BridgeEnv, title_only: bool) -> Result<String, String> {
    let (cdp, session) = browser_pair(env).await;
    let view = env.cache.capture(&cdp, &session).await?;
    env.cache.store(view.clone()).await;
    Ok(if title_only { view.title } else { view.url })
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
