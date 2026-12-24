use super::bridge::BridgeEnv;
use serde_json::{json, Value};

pub(super) async fn view_json(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let (driver, session) = {
        let live = env.browser.read().await;
        (live.driver.clone(), live.session.clone())
    };
    let full_page = args["scope"].as_str() == Some("page");
    let mut view = if full_page {
        env.cache.capture_full_page(&driver, &session).await?
    } else {
        env.cache.capture(&driver, &session).await?
    };
    let budget = args["budget"].as_u64().map(|b| b as usize).unwrap_or(0);
    if budget > 0 {
        doghot_view::apply_budget(&mut view, budget);
    }
    env.cache.store(view.clone()).await;
    let include_text = args["includeText"].as_bool().unwrap_or(true);
    let (px, py) = env.display.pointer();
    let els: Vec<Value> = view
        .elements
        .iter()
        .map(|e| {
            let mut o = json!({
                "id": e.id, "role": e.role, "name": e.name,
                "x": e.rect.x, "y": e.rect.y, "w": e.rect.width, "h": e.rect.height
            });
            if let Some(v) = &e.value {
                o["value"] = json!(v);
            }
            if let Some(h) = e.href.as_deref() {
                o["href"] = json!(h);
            }
            if full_page
                && (e.rect.y + e.rect.height as i32 <= 0 || e.rect.y >= view.screen_height as i32)
            {
                o["offscreen"] = json!(true);
            }
            o
        })
        .collect();
    let mut out = json!({
        "url": view.url,
        "title": view.title,
        "scrollY": view.scroll_y,
        "scrollHeight": view.scroll_height,
        "dialog": view.dialog,
        "pointer": [px, py],
        "elements": els
    });
    if include_text {
        let txt: Vec<Value> = view
            .text
            .iter()
            .map(|t| json!({"role": t.role, "text": t.text, "x": t.x, "y": t.y}))
            .collect();
        out["text"] = Value::Array(txt);
    }
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

pub(super) async fn read_markdown(env: &BridgeEnv, _args: &Value) -> Result<String, String> {
    let (driver, session) = {
        let live = env.browser.read().await;
        (live.driver.clone(), live.session.clone())
    };
    let view = env.cache.capture_full_page(&driver, &session).await?;
    env.cache.store(view.clone()).await;
    Ok(doghot_view::to_markdown(&view))
}

pub fn cap_bytes(mut s: String, max: usize) -> String {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s.push_str("\n...[truncated]");
    s
}
