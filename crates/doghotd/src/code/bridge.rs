//! Async bridge between blocking Boa JS thread and doghotd actions.
use super::effect;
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
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

pub const READ_ONLY_TOOLS: &[&str] = &[
    "view", "view_json", "url", "title", "read", "find", "find_all", "wait_for",
    "tabs_list", "secrets_list", "rest_status", "audit_list",
    "recipes_list", "recipes_get",
];

#[derive(Clone, Copy)]
pub struct ScriptLimits {
    pub max_calls: usize,
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl ScriptLimits {
    pub fn from_env() -> Self {
        let max_calls = env_usize("DOGHOT_MAX_SCRIPT_CALLS", 32, 1, 100);
        let secs = env_usize("DOGHOT_SCRIPT_TIMEOUT_SECS", 60, 1, 300) as u64;
        let max_output_bytes = env_usize("DOGHOT_MAX_OUTPUT_BYTES", 262_144, 4096, 1_048_576);
        Self {
            max_calls,
            timeout: Duration::from_secs(secs),
            max_output_bytes,
        }
    }
}

pub struct BridgeEnv {
    pub browser: BrowserHandle,
    pub display: Arc<doghot_x11::input::Display>,
    pub cache: ViewCache,
    pub pace: Pace,
    pub vault: Arc<Vault>,
    pub guard: Arc<Guard>,
    pub rfb: RfbHub,
}

struct ToolReq {
    tool: String,
    args: Value,
    reply: oneshot::Sender<Result<String, String>>,
}

#[derive(Clone)]
pub struct ScriptBridge {
    tx: mpsc::Sender<ToolReq>,
}

impl ScriptBridge {
    #[cfg(test)]
    pub fn noop() -> Self {
        let (tx, _rx) = mpsc::channel(1);
        Self { tx }
    }

    pub fn call(&self, tool: &str, args: Value) -> Result<String, String> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .blocking_send(ToolReq {
                tool: tool.to_owned(),
                args,
                reply: reply_tx,
            })
            .map_err(|_| "script aborted or timed out".to_owned())?;
        reply_rx
            .blocking_recv()
            .map_err(|_| "script aborted or timed out".to_owned())?
    }
}

pub async fn run_with_bridge(
    env: BridgeEnv,
    read_only_only: bool,
    limits: ScriptLimits,
    runner: impl FnOnce(ScriptBridge, usize) -> Result<String, String> + Send + 'static,
) -> Result<String, String> {
    let (tx, mut rx) = mpsc::channel::<ToolReq>(8);
    let bridge = ScriptBridge { tx };
    let max_out = limits.max_output_bytes;
    let handle = tokio::task::spawn_blocking(move || runner(bridge, max_out));
    let serve = async move {
        let mut count = 0usize;
        while let Some(req) = rx.recv().await {
            count += 1;
            let res = if env.rfb.is_human_active() {
                Err("human_in_control".to_owned())
            } else if count > limits.max_calls {
                Err(format!("exceeded max {} tool calls", limits.max_calls))
            } else if read_only_only && !READ_ONLY_TOOLS.contains(&req.tool.as_str()) {
                Err(format!(
                    "tool '{}' is not read-only; use execute instead",
                    req.tool
                ))
            } else {
                dispatch_internal(&env, &req.tool, &req.args).await
            };
            let _ = req.reply.send(res);
        }
    };
    tokio::pin!(handle);
    tokio::pin!(serve);
    let result = tokio::time::timeout(limits.timeout, async {
        tokio::select! {
            () = &mut serve => handle.await,
            out = &mut handle => out,
        }
    })
    .await;
    match result {
        Ok(Ok(inner)) => inner.map(|s| cap_bytes(s, limits.max_output_bytes)),
        Ok(Err(e)) => Err(format!("script thread failed: {e}")),
        Err(_) => Err(format!(
            "script timed out after {}s",
            limits.timeout.as_secs()
        )),
    }
}

async fn dispatch_internal(env: &BridgeEnv, tool: &str, args: &Value) -> Result<String, String> {
    let t0 = Instant::now();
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
        "secrets_list" => run_prim(env, "secrets", &json!({"operation": "list"})).await,
        "rest_status" => run_prim(env, "rest", &json!({"operation": "status"})).await,
        "audit_list" => serde_json::to_string(&env.guard.audit.recent()).map_err(|e| e.to_string()),
        "reset" => crate::actions::reset_session(&env.browser, &env.cache).await,
        _ => run_prim(env, tool, args).await,
    };
    let ms = t0.elapsed().as_millis() as u64;
    let note = res.as_ref().err().cloned().unwrap_or_default();
    env.guard
        .audit
        .record("code", tool, args, res.is_ok(), ms, note);
    res
}

pub(super) async fn run_prim(env: &BridgeEnv, tool: &str, args: &Value) -> Result<String, String> {
    let (cdp, session) = {
        let live = env.browser.read().await;
        (live.cdp.clone(), live.session.clone())
    };
    let ctx = ActionCtx {
        cdp: &cdp,
        session: &session,
        browser: &env.browser,
        display: &env.display,
        cache: &env.cache,
        pace: env.pace,
        vault: &env.vault,
        guard: &env.guard,
    };
    match crate::actions::run_single(&ctx, tool, args).await? {
        ActionOutput::Text(t) => Ok(t),
        ActionOutput::Image { summary, .. } => Ok(summary),
    }
}

fn env_usize(name: &str, default: usize, min: usize, max: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| (min..=max).contains(v))
        .unwrap_or(default)
}
