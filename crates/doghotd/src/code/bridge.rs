//! Async bridge between blocking Boa JS thread and doghotd actions.
use super::effect;
use super::popup;
use super::view_json::{cap_bytes, read_markdown, view_json};
use crate::{
    actions::{ActionCtx, ActionOutput, ViewCache},
    guard::Guard,
    rfb::RfbHub,
    service::browser::BrowserHandle,
    vault::Vault,
};
use doghot_human::Pace;
use serde_json::{json, Value};
use std::{
    process::Stdio,
    sync::{Arc, OnceLock},
    time::Instant,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader as AsyncBufReader},
    process::Command,
    sync::Semaphore,
};

pub const READ_ONLY_TOOLS: &[&str] = &[
    "view",
    "view_json",
    "url",
    "title",
    "read",
    "find",
    "find_all",
    "wait_for",
    "tabs_list",
    "secrets_list",
    "rest_status",
    "audit_list",
    "recipes_list",
    "recipes_get",
    "downloads",
];

#[cfg(feature = "code-js")]
pub use super::js_worker::{run_worker, ScriptBridge};
pub use super::mode::ScriptLimits;

pub struct BridgeEnv {
    pub browser: BrowserHandle,
    pub display: Arc<doghot_x11::input::Display>,
    pub cache: ViewCache,
    pub pace: Pace,
    pub vault: Arc<Vault>,
    pub guard: Arc<Guard>,
    pub rfb: RfbHub,
}

pub async fn run_with_bridge(
    env: BridgeEnv,
    read_only_only: bool,
    limits: ScriptLimits,
    code: String,
) -> Result<String, String> {
    static SLOT: OnceLock<Arc<Semaphore>> = OnceLock::new();
    let _permit = SLOT
        .get_or_init(|| Arc::new(Semaphore::new(1)))
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| e.to_string())?;
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("js-worker")
        .env_remove("DOGHOT_TOKEN_AGENT")
        .env_remove("DOGHOT_TOKEN_HUMAN")
        .env_remove("DOGHOT_AGENT_TOKEN")
        .env_remove("DOGHOT_HUMAN_TOKEN")
        .env_remove("DOGHOT_VAULT_AGE_KEY")
        .env_remove("DOGHOT_VIEWER_PIN")
        .env(
            "DOGHOT_WORKER_CPU_SECS",
            limits.timeout.as_secs().saturating_add(1).to_string(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("worker stdin unavailable")?;
    let stdout = child.stdout.take().ok_or("worker stdout unavailable")?;
    stdin
        .write_all(
            serde_json::to_string(&json!({"code": code}))
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )
        .await
        .map_err(|e| e.to_string())?;
    stdin.write_all(b"\n").await.map_err(|e| e.to_string())?;
    let mut stdout = AsyncBufReader::new(stdout);
    let mut count = 0usize;
    let mut last_tool = String::from("start");
    let result = tokio::time::timeout(limits.timeout, async {
        loop {
            let mut line = String::new();
            stdout
                .read_line(&mut line)
                .await
                .map_err(|e| e.to_string())?;
            if line.is_empty() {
                return Err("JS worker exited".to_owned());
            }
            let msg: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if let Some(tool) = msg["tool"].as_str() {
                count += 1;
                tool.clone_into(&mut last_tool);
                let args = msg.get("args").cloned().unwrap_or(Value::Null);
                let res = if count > limits.max_calls {
                    Err(format!(
                        "limit of {} doghot calls per script reached; this call did not run, \
                         the earlier ones did. Continue in another execute from the current \
                         page, do not repeat them",
                        limits.max_calls
                    ))
                } else if env.rfb.is_human_active() {
                    Err("human_in_control".into())
                } else if read_only_only && !READ_ONLY_TOOLS.contains(&tool) {
                    Err("this call changes the page: run the script with execute, not query".into())
                } else {
                    take_tab_back(&env).await;
                    dispatch_internal(&env, tool, &args).await
                };
                stdin
                    .write_all(
                        serde_json::to_string(&res)
                            .map_err(|e| e.to_string())?
                            .as_bytes(),
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                stdin.write_all(b"\n").await.map_err(|e| e.to_string())?;
            } else {
                let result: Result<String, String> =
                    serde_json::from_value(msg).map_err(|e| e.to_string())?;
                let _ = child.wait().await;
                return result;
            }
        }
    })
    .await;
    match result {
        Ok(Ok(inner)) => Ok(cap_bytes(inner, limits.max_output_bytes)),
        Ok(Err(e)) => Err(format!("script worker failed: {e}")),
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            release_input(&env.display);
            Err(format!(
                "script timed out after {}s during {last_tool} (call {count}); \
                 earlier calls already ran, check url()/view() before retrying",
                limits.timeout.as_secs()
            ))
        }
    }
}

/// The person may have left another tab in front, and the pointer clicks what
/// is in front.
async fn take_tab_back(env: &BridgeEnv) {
    if env.rfb.take_touched() {
        let (driver, session) = {
            let live = env.browser.read().await;
            (live.driver.clone(), live.session.clone())
        };
        driver.bring_to_front(&session).await;
    }
}

/// A cancelled action can leave a button or modifier held, which would turn
/// all later typing into shortcuts.
fn release_input(display: &doghot_x11::input::Display) {
    for button in 1..=3 {
        display.button(button, false);
    }
    // Shift, Control, Alt and Super, left and right.
    for symbol in [
        0xffe1, 0xffe2, 0xffe3, 0xffe4, 0xffe9, 0xffea, 0xffeb, 0xffec,
    ] {
        let _ = display.key(symbol, false);
    }
}

async fn dispatch_internal(env: &BridgeEnv, tool: &str, args: &Value) -> Result<String, String> {
    let t0 = Instant::now();
    if !(tool.starts_with("recipes_") || matches!(tool, "audit_list" | "rest_status" | "handoff")) {
        crate::actions::ensure_active_tab(&env_driver(env).await, &env.browser).await?;
    }
    let res = match tool {
        "view_json" => view_json(env, args).await,
        "read" => read_markdown(env, args).await,
        "url" => effect::run_url_title(env, false).await,
        "title" => effect::run_url_title(env, true).await,
        "find" => effect::run_find(env, args, false).await,
        "find_all" => effect::run_find(env, args, true).await,
        "wait_for" => effect::run_wait_for(env, args).await,
        "click" => effect::smart_click(env, args).await,
        "fill" => effect::smart_fill(env, args).await,
        "dismiss_cookies" => effect::smart_dismiss_cookies(env).await,
        "recipes_list" | "recipes_get" | "recipes_save" | "recipes_delete" => {
            effect::run_recipe(tool, args)
        }
        "tabs_list" => run_prim(env, "tabs", &json!({"operation": "list"})).await,
        "secrets" if args["operation"] == "fill" => popup::fill_secret(env, args).await,
        "secrets_list" => run_prim(env, "secrets", &json!({"operation": "list"})).await,
        "rest_status" => run_prim(env, "rest", &json!({"operation": "status"})).await,
        "audit_list" => serde_json::to_string(&env.guard.audit.recent()).map_err(|e| e.to_string()),
        "reset" => crate::actions::reset_session(&env.browser, &env.cache).await,
        "handoff" => ask_for_help(env, args),
        _ => run_prim(env, tool, args).await,
    };
    let unchecked = matches!(
        tool,
        "audit_list" | "secrets_list" | "rest_status" | "downloads" | "reset" | "handoff"
    ) || tool.starts_with("recipes_");
    let res = if unchecked {
        res
    } else {
        crate::actions::check_landed(&env_driver(env).await, &env.browser, &env.guard, &env.cache)
            .await
            .and(res)
    };
    let res = res
        .map(|text| env.guard.scrub.scrub(&text))
        .map_err(|error| env.guard.scrub.scrub(&error));
    let ms = t0.elapsed().as_millis() as u64;
    let note = res.as_ref().err().cloned().unwrap_or_default();
    env.guard
        .audit
        .record("code", tool, args, res.is_ok(), ms, note);
    res
}

/// Opens the remote help door and hands the agent the link to send.
fn ask_for_help(env: &BridgeEnv, args: &Value) -> Result<String, String> {
    let viewer = &env.guard.viewer;
    let approving = env.guard.approvals.question().is_some();
    let watch = args["watch"].as_bool().unwrap_or(false) && !approving;
    let (url, code, secs) =
        viewer.open_door(args["reason"].as_str().unwrap_or(""), approving, watch)?;
    let pin = if viewer.has_pin() {
        " and type their PIN"
    } else {
        ""
    };
    let finish = if approving {
        "approve or reject"
    } else {
        "do it, press Done"
    };
    let next = if watch {
        format!(
            "Send the person only this url: they open it{pin} and see the screen. Keep working, do not \
             wait. If something answers human_in_control they took over: stop, tell them and end \
             your turn."
        )
    } else {
        format!(
            "End your turn: send the person only this url and what you need. They open it{pin}, \
             {finish} and reply. Then continue on this same tab. The link works once. Call handoff \
             only once and wait for their reply. Never open the link yourself."
        )
    };
    // After the `#` the code stays in the browser: no server or tunnel logs it.
    let url = format!("{url}/#{code}");
    Ok(json!({"url": url, "expiresInSecs": secs, "next": next}).to_string())
}

async fn env_driver(env: &BridgeEnv) -> crate::driver::DriverHandle {
    env.browser.read().await.driver.clone()
}

pub(super) async fn run_prim(env: &BridgeEnv, tool: &str, args: &Value) -> Result<String, String> {
    let (driver, session) = {
        let live = env.browser.read().await;
        (live.driver.clone(), live.session.clone())
    };
    let ctx = ActionCtx {
        driver: &driver,
        session: &session,
        browser: &env.browser,
        display: &env.display,
        cache: &env.cache,
        pace: env.pace,
        vault: &env.vault,
        guard: &env.guard,
    };
    match crate::actions::run(&ctx, tool, args).await? {
        ActionOutput::Text(t) => Ok(t),
        ActionOutput::Image { summary, .. } => Ok(summary),
    }
}
