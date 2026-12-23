use doghot_human::Pace;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

mod batch;
pub(crate) mod dialog;
mod input;
mod keyboard;
mod secrets;
mod tab_park;
mod tabs;
mod target;
pub mod view;

pub use view::ViewCache;

pub enum ActionOutput {
    Text(String),
    Image {
        data_b64: String,
        mime_type: String,
        summary: String,
    },
}

pub struct ActionCtx<'a> {
    pub cdp: &'a doghot_cdp::CdpClient,
    pub session: &'a str,
    pub browser: &'a crate::service::browser::BrowserHandle,
    pub display: &'a Arc<doghot_x11::input::Display>,
    pub cache: &'a ViewCache,
    pub pace: Pace,
    pub vault: &'a Arc<crate::vault::Vault>,
    pub guard: &'a Arc<crate::guard::Guard>,
}

/// Serializes actions: X11 pointer/keyboard and the CDP session are global
/// state, so two actions at once would interleave their input.
static ACTION_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn run(ctx: &ActionCtx<'_>, name: &str, args: &Value) -> Result<ActionOutput, String> {
    // The "run" batch holds this lock once for all its steps: it dispatches
    // through run_single instead of re-entering run.
    let _lock = ACTION_LOCK.lock().await;
    let mut outcome = dispatch(ctx, name, args).await;
    if !matches!(name, "rest" | "secrets" | "downloads" | "wait") {
        if let Err(reason) = check_landed(ctx.cdp, ctx.browser, ctx.guard, ctx.cache).await {
            outcome = Err(reason);
        }
    }
    let scrub = |text: &str| ctx.guard.scrub.scrub(text);
    match outcome {
        Ok(ActionOutput::Text(text)) => Ok(ActionOutput::Text(scrub(&text))),
        Ok(ActionOutput::Image {
            data_b64,
            mime_type,
            summary,
        }) => Ok(ActionOutput::Image {
            data_b64,
            mime_type,
            summary: scrub(&summary),
        }),
        Err(error) => Err(scrub(&error)),
    }
}

/// A page can move itself (redirects, scripts, links), so the address is
/// checked again before anything read from it reaches the agent.
pub(crate) async fn check_landed(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
    guard: &crate::guard::Guard,
    cache: &ViewCache,
) -> Result<(), String> {
    let (target_id, session) = {
        let live = browser.read().await;
        (live.target_id.clone(), live.session.clone())
    };
    let url = cdp
        .call(None, "Target.getTargets", json!({}))
        .await
        .ok()
        .and_then(|targets| {
            targets["targetInfos"]
                .as_array()?
                .iter()
                .find(|info| info["targetId"] == target_id.as_str())?["url"]
                .as_str()
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let inner = url.strip_prefix("blob:").unwrap_or(&url);
    let internal = ["about:", "data:", "chrome-error:", "chrome://new"];
    if inner.is_empty() || internal.iter().any(|prefix| inner.starts_with(prefix)) {
        return Ok(());
    }
    if let Err(reason) = guard.net.check_url_resolved(inner).await {
        let _ = cdp
            .call(
                Some(&session),
                "Page.navigate",
                json!({"url": "about:blank"}),
            )
            .await;
        cache.clear().await;
        return Err(format!(
            "blocked: {reason}; the page went there by itself and was closed"
        ));
    }
    Ok(())
}
async fn dispatch(ctx: &ActionCtx<'_>, name: &str, args: &Value) -> Result<ActionOutput, String> {
    tabs::ensure_active_target(ctx.cdp, ctx.browser).await?;
    if name == "run" {
        return batch::handle_run(ctx, args).await;
    }
    // ctx.session was captured before the check above, which may have
    // reattached to another tab: run with the live session.
    let session = ctx.browser.read().await.session.clone();
    // Dialog events only arrive from sessions with the Page domain on, and popups and
    // new tabs get fresh sessions. Enabling it twice is a no-op.
    match dialog::open(&session) {
        None => {
            let _ = ctx.cdp.call(Some(&session), "Page.enable", json!({})).await;
        }
        // These need the blocked renderer and would only hit the CDP timeout.
        Some(dlg) if matches!(name, "navigate" | "upload") => return Err(dlg.note()),
        Some(_) => {}
    }
    let ctx = ActionCtx {
        cdp: ctx.cdp,
        session: &session,
        browser: ctx.browser,
        display: ctx.display,
        cache: ctx.cache,
        pace: ctx.pace,
        vault: ctx.vault,
        guard: ctx.guard,
    };
    run_single(&ctx, name, args).await
}

/// Moves to a living tab when the active one closed itself, e.g. a login popup.
pub(crate) async fn ensure_active_tab(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
) -> Result<(), String> {
    tabs::ensure_active_target(cdp, browser).await
}

pub async fn reset_session(
    browser: &crate::service::browser::BrowserHandle,
    cache: &ViewCache,
) -> Result<String, String> {
    let (cdp, active_id) = {
        let mut live = browser.write().await;
        live.parked.clear();
        (live.cdp.clone(), live.target_id.clone())
    };
    tab_park::park_background_tabs(&cdp, browser, &active_id).await;
    browser.write().await.parked.clear();
    let session = browser.read().await.session.clone();
    cdp.call(
        Some(&session),
        "Page.navigate",
        json!({"url": "about:blank"}),
    )
    .await
    .map_err(|e| e.to_string())?;
    let _ = cdp
        .call(
            None,
            "Memory.simulatePressureNotification",
            json!({"level": "critical"}),
        )
        .await;
    cache.clear().await;
    Ok("session reset to about:blank".into())
}

pub(crate) async fn run_single(
    ctx: &ActionCtx<'_>,
    name: &str,
    args: &Value,
) -> Result<ActionOutput, String> {
    let (cdp, session, display, pace) = (ctx.cdp, ctx.session, ctx.display, ctx.pace);
    match name {
        "view" => view::handle_view(cdp, session, display, ctx.cache, args).await,
        "navigate" => {
            let url = args["url"].as_str().ok_or("url is required")?;
            ctx.guard.net.check_url_resolved(url).await?;
            let wait_mode = args["wait"].as_str().unwrap_or("load");
            let timeout_ms = args["timeout"].as_u64().unwrap_or(15_000);
            let ms = crate::code::wait::navigate_and_wait(cdp, session, url, wait_mode, timeout_ms)
                .await?;
            let _ = cdp
                .call(Some(session), "Page.bringToFront", json!({}))
                .await;
            if display.pointer().1 < 100 {
                display.move_to(640, 450);
            }
            display.focus_under_pointer();
            let (view_url, mut view_title, view_dialog, blocked, thin) =
                match crate::code::wait_hydrate::capture_hydrated(
                    ctx.cache, cdp, session, wait_mode, timeout_ms,
                )
                .await
                {
                    Ok(view) => (
                        if view.url.is_empty() {
                            url.to_owned()
                        } else {
                            view.url.clone()
                        },
                        view.title.clone(),
                        view.dialog.clone(),
                        view::detect_blocked(&view),
                        view.elements.len() < 5
                            && view
                                .text
                                .iter()
                                .map(|t| t.text.chars().count())
                                .sum::<usize>()
                                < 200,
                    ),
                    Err(_) => (url.to_owned(), String::new(), None, None, false),
                };
            if view_title.is_empty() {
                let tid = ctx.browser.read().await.target_id.clone();
                view_title = crate::code::effect::target_title(cdp, &tid).await;
            }
            let mut reply = json!({
                "ok": true, "url": view_url, "title": view_title,
                "ms": ms, "dialog": view_dialog, "blocked": blocked,
            });
            // An agent once took an empty page for "no results".
            if thin {
                reply["hint"] = json!("little content: the page may be blocked, still loading or the URL wrong; check read() or use the site's own search box");
            }
            Ok(ActionOutput::Text(reply.to_string()))
        }
        "tabs" => tabs::handle_tabs(cdp, ctx.browser, ctx.guard, args)
            .await
            .map(ActionOutput::Text),
        "wait" => {
            let ms = args["ms"].as_u64().unwrap_or(500).min(30_000);
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Ok(ActionOutput::Text(format!("waited {ms}ms")))
        }
        "move" | "click" | "drag" => input::click_or_drag(ctx, name, args)
            .await
            .map(ActionOutput::Text),
        "scroll" | "type" => {
            // A newline submits forms like Enter, and a space presses a focused button.
            if let Some(text) = args["text"].as_str() {
                let detail = if text.contains(['\n', '\r']) {
                    Some("submit Enter")
                } else {
                    text.contains(' ').then_some("type with Space")
                };
                if let Some(detail) = detail {
                    input::approve_activation(cdp, ctx.browser, ctx.guard, "type", detail).await?;
                }
            }
            if let Some(at) = args["at"].as_str().filter(|_| name == "scroll") {
                let (x, y, w, _) = input::resolve_target(at, cdp, session, ctx.cache).await?;
                input::move_pointer(display, x, y, w, pace).await;
            }
            input::scroll_and_type(display, pace, name, args)
                .await
                .map(ActionOutput::Text)
        }
        "key" => {
            let combo = args["combo"].as_str().ok_or("combo is required")?;
            let symbols = doghot_x11::keys::parse_combo(combo)?;
            if input::reaches_browser_ui(&symbols) {
                return Err("blocked: browser UI shortcut; use navigate() or tabs".into());
            }
            if input::combo_activates(&symbols) {
                let detail = if symbols.iter().any(|&s| s == 0xff0d || s == 0xff8d) {
                    "submit Enter".to_owned()
                } else {
                    format!("key {combo}")
                };
                input::approve_activation(cdp, ctx.browser, ctx.guard, "key", &detail).await?;
            }
            let hold = Duration::from_millis(pace.key_hold_ms());
            for symbol in &symbols {
                display.key(*symbol, true).map_err(|e| format!("{e:?}"))?;
                tokio::time::sleep(hold).await;
            }
            for symbol in symbols.iter().rev() {
                display.key(*symbol, false).map_err(|e| format!("{e:?}"))?;
                tokio::time::sleep(hold).await;
            }
            let (px, py) = display.pointer();
            Ok(ActionOutput::Text(format!(
                "key {combo} | pointer=({px},{py})"
            )))
        }
        "dialog" => dialog::handle(cdp, session, args)
            .await
            .map(ActionOutput::Text),
        "rest" => handle_rest(cdp, args).await.map(ActionOutput::Text),
        "secrets" => secrets::handle_secrets(ctx, args)
            .await
            .map(ActionOutput::Text),
        "upload" => {
            let target = args["target"].as_str().ok_or("target is required")?;
            let path = args["path"].as_str().ok_or("path is required")?;
            upload_file(ctx, target, path).await.map(ActionOutput::Text)
        }
        "downloads" => list_downloads().map(ActionOutput::Text),
        _ => Err("unknown tool".into()),
    }
}

/// Uploads a file from the upload dir into the `input[type=file]` element
/// under the target, resolving the element the same way clicks do.
async fn upload_file(ctx: &ActionCtx<'_>, target: &str, path: &str) -> Result<String, String> {
    let root = std::fs::canonicalize(crate::service::browser::upload_dir())
        .map_err(|_| "upload dir missing or unreadable".to_owned())?;
    // Relative paths are names inside the upload dir, not the daemon's cwd.
    // canonicalize resolves symlinks, so a link pointing outside is refused.
    let file =
        std::fs::canonicalize(root.join(path)).map_err(|e| format!("cannot open {path}: {e}"))?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err("file must be a regular file inside the upload dir".into());
    }
    let element = file_input(ctx, target).await?;
    let mut params = json!({"files": [file.display().to_string()]});
    params[element.0] = json!(element.1);
    ctx.cdp
        .call(Some(ctx.session), "DOM.setFileInputFiles", params)
        .await
        .map_err(|e| format!("DOM.setFileInputFiles failed: {e}"))?;
    Ok(format!("uploaded {} to {target}", file.display()))
}

/// Sites usually hide the real input behind a button, so besides the element
/// under the target accept the only file input of the page, or `file:N`.
async fn file_input(ctx: &ActionCtx<'_>, target: &str) -> Result<(&'static str, i64), String> {
    let index = target
        .strip_prefix("file:")
        .and_then(|n| n.parse::<usize>().ok());
    if index.is_none() {
        let (x, y, _, _) = input::resolve_target(target, ctx.cdp, ctx.session, ctx.cache).await?;
        if let Some((backend, _, node)) = input::hit_node(ctx.cdp, ctx.session, x, y).await {
            if is_file_input(&node) {
                return Ok(("backendNodeId", backend));
            }
        }
    }
    let document = ctx
        .cdp
        .call(Some(ctx.session), "DOM.getDocument", json!({"depth": 0}))
        .await
        .map_err(|e| e.to_string())?;
    let found = ctx
        .cdp
        .call(
            Some(ctx.session),
            "DOM.querySelectorAll",
            json!({"nodeId": document["root"]["nodeId"], "selector": "input[type=file]"}),
        )
        .await
        .map_err(|e| e.to_string())?;
    let inputs = found["nodeIds"].as_array().map_or(&[][..], Vec::as_slice);
    let chosen = match index {
        Some(n) => inputs.get(n),
        None if inputs.len() == 1 => inputs.first(),
        None => None,
    };
    chosen
        .and_then(Value::as_i64)
        .map(|node| ("nodeId", node))
        .ok_or_else(|| {
            format!(
                "no file input under target; the page has {} file inputs, use target \"file:0\" onwards",
                inputs.len()
            )
        })
}

/// DOM.describeNode reports attributes as a flat name/value array.
fn is_file_input(node: &Value) -> bool {
    if !node["nodeName"]
        .as_str()
        .unwrap_or_default()
        .eq_ignore_ascii_case("input")
    {
        return false;
    }
    let attrs = node["attributes"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    attrs.chunks(2).any(|pair| {
        pair.first()
            .and_then(Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case("type"))
            && pair
                .get(1)
                .and_then(Value::as_str)
                .is_some_and(|value| value.eq_ignore_ascii_case("file"))
    })
}

fn list_downloads() -> Result<String, String> {
    let root = crate::service::browser::download_dir();
    let entries =
        std::fs::read_dir(&root).map_err(|e| format!("cannot read {}: {e}", root.display()))?;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() {
            files.push(json!({
                "name": entry.file_name().to_string_lossy(),
                "size": meta.len(),
            }));
        }
    }
    serde_json::to_string(&files).map_err(|e| e.to_string())
}

async fn handle_rest(cdp: &doghot_cdp::CdpClient, args: &Value) -> Result<String, String> {
    match args["operation"].as_str().unwrap_or("status") {
        "status" => Ok(serde_json::to_string(&crate::rest_runtime::pending_json())
            .unwrap_or_else(|_| "[]".into())),
        "answer" => {
            crate::rest_runtime::answer(
                cdp,
                args["id"].as_str().ok_or("proposal id is required")?,
                args["answer"].as_str().ok_or("answer is required")?,
            )
            .await
        }
        _ => Err("rest operation must be status or answer".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::target::{parse_id, parse_xy};

    #[test]
    fn parses_xy_and_element_id_targets() {
        assert_eq!(parse_xy("120, 340").unwrap(), Some((120, 340)));
        assert_eq!(parse_xy("#12").unwrap(), None);
        assert_eq!(parse_id("#12").unwrap(), 12);
        assert_eq!(parse_id("7").unwrap(), 7);
        assert!(parse_id("not-an-id").is_err());
        assert!(parse_xy("bad,10").is_err());
    }
}
