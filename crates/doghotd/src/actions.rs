use crate::driver::{dialog::open as open_dialog, DriverHandle, Hit, Node};
use crate::guard::permit::{Aim, Gesture};
use doghot_human::Pace;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

mod batch;
mod dialog;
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
    pub driver: &'a DriverHandle,
    pub session: &'a str,
    pub browser: &'a crate::service::browser::BrowserHandle,
    pub display: &'a Arc<doghot_x11::input::Display>,
    pub cache: &'a ViewCache,
    pub pace: Pace,
    pub vault: &'a Arc<crate::vault::Vault>,
    pub guard: &'a Arc<crate::guard::Guard>,
}

/// Serializes actions: X11 pointer/keyboard and the browser session are global
/// state, so two actions at once would interleave their input.
static ACTION_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn run(ctx: &ActionCtx<'_>, name: &str, args: &Value) -> Result<ActionOutput, String> {
    // The "run" batch holds this lock once for all its steps: it dispatches
    // through run_single instead of re-entering run.
    let _lock = ACTION_LOCK.lock().await;
    let mut outcome = dispatch(ctx, name, args).await;
    if !matches!(name, "rest" | "secrets" | "downloads" | "wait") {
        if let Err(reason) = check_landed(ctx.driver, ctx.browser, ctx.guard, ctx.cache).await {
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
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
    guard: &crate::guard::Guard,
    cache: &ViewCache,
) -> Result<(), String> {
    let (target_id, session) = {
        let live = browser.read().await;
        (live.target_id.clone(), live.session.clone())
    };
    let url = driver
        .tabs()
        .await
        .ok()
        .and_then(|tabs| tabs.get(&target_id).map(|tab| tab.url.clone()))
        .unwrap_or_default();
    if let Err(reason) = guard.net.check_page(&url).await {
        let _ = driver.show_blank(&session).await;
        cache.clear().await;
        return Err(format!(
            "blocked: {reason}; the page went there by itself and was closed"
        ));
    }
    Ok(())
}
async fn dispatch(ctx: &ActionCtx<'_>, name: &str, args: &Value) -> Result<ActionOutput, String> {
    tabs::ensure_active_target(ctx.driver, ctx.browser).await?;
    if name == "run" {
        return batch::handle_run(ctx, args).await;
    }
    // ctx.session was captured before the check above, which may have
    // reattached to another tab: run with the live session.
    let session = ctx.browser.read().await.session.clone();
    // Popups and new tabs get fresh sessions, without dialog events yet.
    match open_dialog(&session) {
        None => ctx.driver.enable_events(&session).await,
        // These need the blocked renderer and would only hit the CDP timeout.
        Some(dlg) if name == "navigate" || (name == "upload" && !dlg.is_chooser()) => {
            return Err(dlg.note())
        }
        Some(_) => {}
    }
    let ctx = ActionCtx {
        driver: ctx.driver,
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

pub(crate) use tabs::{active_url, return_to};

/// Moves to a living tab when the active one closed itself, e.g. a login popup.
pub(crate) async fn ensure_active_tab(
    driver: &DriverHandle,
    browser: &crate::service::browser::BrowserHandle,
) -> Result<(), String> {
    tabs::ensure_active_target(driver, browser).await
}

pub async fn reset_session(
    browser: &crate::service::browser::BrowserHandle,
    cache: &ViewCache,
) -> Result<String, String> {
    let driver = {
        let mut live = browser.write().await;
        live.parked.clear();
        live.driver.clone()
    };
    // The active tab may be a popup that closed itself.
    tabs::ensure_active_target(&driver, browser).await?;
    let active_id = browser.read().await.target_id.clone();
    tab_park::park_background_tabs(&driver, browser, &active_id).await;
    browser.write().await.parked.clear();
    let session = browser.read().await.session.clone();
    driver.show_blank(&session).await?;
    let _ = driver.relieve_memory().await;
    cache.clear().await;
    Ok("session reset to about:blank".into())
}

pub(crate) async fn run_single(
    ctx: &ActionCtx<'_>,
    name: &str,
    args: &Value,
) -> Result<ActionOutput, String> {
    let (driver, session, display, pace) = (ctx.driver, ctx.session, ctx.display, ctx.pace);
    if matches!(
        name,
        "move" | "click" | "drag" | "scroll" | "type" | "key" | "secrets"
    ) {
        driver.ready(session).await?;
    }
    // Clicks, drags, keys, typing and fills void it themselves, unless they are
    // the one asked about.
    if matches!(
        name,
        "dialog" | "navigate" | "tabs" | "scroll" | "move" | "rest"
    ) && !(name == "tabs" && args["operation"] == "list")
    {
        ctx.guard.approvals.void();
    }
    match name {
        "view" => view::handle_view(driver, session, display, ctx.cache, args).await,
        "navigate" => {
            let url = args["url"].as_str().ok_or("url is required")?;
            ctx.guard.net.check_url_resolved(url).await?;
            let wait_mode = args["wait"].as_str().unwrap_or("load");
            let timeout_ms = args["timeout"].as_u64().unwrap_or(15_000);
            let ms = driver.navigate(session, url, wait_mode, timeout_ms).await?;
            driver.bring_to_front(session).await;
            if display.pointer().1 < 100 {
                display.move_to(640, 450);
            }
            display.focus_under_pointer();
            let (view_url, mut view_title, view_dialog, blocked, thin) =
                match crate::code::wait_hydrate::capture_hydrated(
                    ctx.cache, driver, session, wait_mode, timeout_ms,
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
                view_title = crate::code::effect::target_title(driver, &tid).await;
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
        "tabs" => tabs::handle_tabs(driver, ctx.browser, ctx.guard, args)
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
        "scroll" => {
            if let Some(at) = args["at"].as_str() {
                let (x, y, w, _) = input::resolve_target(at, driver, session, ctx.cache).await?;
                input::move_pointer(display, x, y, w, pace).await;
            }
            Ok(ActionOutput::Text(input::scroll(display, pace, args).await))
        }
        "type" => input::type_checked(ctx, args).await.map(ActionOutput::Text),
        "key" => {
            let combo = args["combo"].as_str().ok_or("combo is required")?;
            let symbols = doghot_x11::keys::parse_combo(combo)?;
            if input::reaches_browser_ui(&symbols) {
                return Err("blocked: browser UI shortcut; use navigate() or tabs".into());
            }
            let later = input::remote(ctx).then(|| input::Later {
                gesture: Gesture {
                    action: "key",
                    button: 0,
                    count: 1,
                    from: Aim::Focus,
                    to: None,
                    what: combo.to_owned(),
                },
                how: format!("Press {combo} on"),
                again: "repeat exactly the same doghot.key call, with nothing else before it"
                    .into(),
            });
            if let Some(later) = &later {
                let tab = ctx.browser.read().await.tab_mark;
                ctx.guard.approvals.keep_only(tab, &later.gesture);
            }
            // An access key presses something that does not have the keyboard: it
            // is not asked about here, a click on it is.
            if let Some(key) =
                input::access_key(&symbols).filter(|_| ctx.guard.approvals.is_configured())
            {
                let names = driver.access_keys(session, key).await?;
                if ctx.guard.approvals.needs_click_approval("unknown", &names) {
                    return Err(format!(
                        "key {combo} would press {}, which needs approval; nothing was sent: \
                         click it instead",
                        ctx.guard.scrub.scrub(&names)
                    ));
                }
            }
            if input::combo_activates(&symbols) {
                let press = input::press_of(&symbols);
                let detail = if press == Some(crate::driver::Press::Enter) {
                    "submit Enter".to_owned()
                } else {
                    format!("key {combo}")
                };
                input::approve_activation(
                    ctx,
                    "key",
                    &detail,
                    press,
                    &mut Default::default(),
                    later,
                )
                .await?;
                driver.check_keys().await?;
            }
            // Whatever a person was asked about may not be there after this.
            ctx.guard.approvals.void();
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
        "dialog" => dialog::handle(ctx, args).await.map(ActionOutput::Text),
        "rest" => handle_rest(driver, args).await.map(ActionOutput::Text),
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
    if ctx.driver.uses_file_chooser() {
        choose_file(ctx, target, &file).await?;
        return Ok(format!("uploaded {} to {target}", file.display()));
    }
    let element = file_input(ctx, target).await?;
    ctx.guard.approvals.void();
    ctx.driver.set_file(ctx.session, element, &file).await?;
    Ok(format!("uploaded {} to {target}", file.display()))
}

/// Clicks the target like `click` does, approvals included, and picks the file
/// in the chooser that opens.
async fn choose_file(
    ctx: &ActionCtx<'_>,
    target: &str,
    file: &std::path::Path,
) -> Result<(), String> {
    let (driver, session) = (ctx.driver, ctx.session);
    // One left open may belong to another input.
    driver.dismiss_file_chooser(session).await?;
    driver.ready(session).await?;
    let target = match target.strip_prefix("file:") {
        Some(index) => {
            let inputs = driver.file_inputs(session).await?;
            let input = index.parse().ok().and_then(|n: usize| inputs.get(n));
            let input = input.ok_or_else(|| {
                format!(
                    "the page has {} visible file inputs without a file; for any other \
                     use the button or label that opens it as target",
                    inputs.len()
                )
            })?;
            let (x, y) = driver.point_of(session, *input).await?;
            format!("{x},{y}")
        }
        None => target.to_owned(),
    };
    input::click_or_drag(ctx, "click", &json!({"target": target})).await?;
    driver.choose_file(session, file).await
}

/// Sites usually hide the real input behind a button, so besides the element
/// under the target accept the only file input of the page, or `file:N`.
async fn file_input(ctx: &ActionCtx<'_>, target: &str) -> Result<Node, String> {
    let index = target
        .strip_prefix("file:")
        .and_then(|n| n.parse::<usize>().ok());
    if index.is_none() {
        let (x, y, _, _) =
            input::resolve_target(target, ctx.driver, ctx.session, ctx.cache).await?;
        if let Some(hit) = ctx.driver.hit(ctx.session, x, y).await {
            if is_file_input(&hit) {
                return Ok(hit.node);
            }
        }
    }
    let inputs = ctx.driver.file_inputs(ctx.session).await?;
    let chosen = match index {
        Some(n) => inputs.get(n),
        None if inputs.len() == 1 => inputs.first(),
        None => None,
    };
    chosen.copied().ok_or_else(|| {
        format!(
            "no file input under target; the page has {} file inputs, use target \"file:0\" onwards",
            inputs.len()
        )
    })
}

fn is_file_input(hit: &Hit) -> bool {
    hit.tag == "input"
        && hit
            .attribute("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("file"))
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

async fn handle_rest(driver: &DriverHandle, args: &Value) -> Result<String, String> {
    match args["operation"].as_str().unwrap_or("status") {
        "status" => Ok(serde_json::to_string(&crate::rest_runtime::pending_json())
            .unwrap_or_else(|_| "[]".into())),
        "answer" => {
            crate::rest_runtime::answer(
                driver,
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
        assert!(parse_xy("10,65546").is_err());
    }
}
