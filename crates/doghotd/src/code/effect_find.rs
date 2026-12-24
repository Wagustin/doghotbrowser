use super::browser_pair;
use crate::code::{bridge::BridgeEnv, select};
use doghot_proto::Element;
use serde_json::{json, Value};

fn el_json(el: &Element, screen_height: u32, full_page: bool) -> Value {
    let mut o = json!({
        "id": el.id, "role": el.role, "name": el.name,
        "x": el.rect.x, "y": el.rect.y, "w": el.rect.width, "h": el.rect.height,
    });
    if let Some(v) = &el.value {
        o["value"] = json!(v);
    }
    if let Some(h) = el.href.as_deref() {
        o["href"] = json!(h);
    }
    if full_page && (el.rect.y + el.rect.height as i32 <= 0 || el.rect.y >= screen_height as i32) {
        o["offscreen"] = json!(true);
    }
    o
}

pub(in crate::code) async fn run_find(
    env: &BridgeEnv,
    args: &Value,
    all: bool,
) -> Result<String, String> {
    let loc = args
        .get("locator")
        .and_then(select::Locator::from_value)
        .or_else(|| select::Locator::from_value(args))
        .ok_or("locator requires role, name, or text")?;
    let scope = args["scope"]
        .as_str()
        .or_else(|| args["locator"]["scope"].as_str());
    let (driver, session) = browser_pair(env).await;
    let (view, full_page) = if all {
        if scope == Some("viewport") {
            (env.cache.capture(&driver, &session).await?, false)
        } else {
            (env.cache.capture_full_page(&driver, &session).await?, true)
        }
    } else if scope == Some("page") {
        (env.cache.capture_full_page(&driver, &session).await?, true)
    } else {
        let vp = env.cache.capture(&driver, &session).await?;
        if scope == Some("viewport") || select::resolve_one(&vp, &loc).is_ok() {
            (vp, false)
        } else {
            let full = env.cache.capture_full_page(&driver, &session).await?;
            if select::resolve_one(&full, &loc).is_ok() {
                (full, true)
            } else {
                (vp, false)
            }
        }
    };
    let sh = view.screen_height;
    env.cache.store(view.clone()).await;
    let out = if all {
        let items = select::match_all(&view, &loc)
            .into_iter()
            .map(|e| el_json(e, sh, full_page))
            .collect();
        Value::Array(items)
    } else {
        el_json(select::resolve_one(&view, &loc)?, sh, full_page)
    };
    serde_json::to_string(&out).map_err(|e| e.to_string())
}
