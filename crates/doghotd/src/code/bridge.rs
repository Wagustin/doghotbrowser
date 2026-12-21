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
use std::{io::{BufRead, BufReader, Write}, process::Stdio, sync::{Arc, OnceLock}, time::Instant};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader as AsyncBufReader}, process::Command, sync::Semaphore};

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
];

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

#[derive(Clone)]
pub struct ScriptBridge {
    worker_io: Option<Arc<std::sync::Mutex<(BufReader<std::io::Stdin>, std::io::Stdout)>>>,
}

impl ScriptBridge {
    #[cfg(test)]
    pub fn noop() -> Self {
        Self { worker_io: None }
    }

    pub fn call(&self, tool: &str, args: Value) -> Result<String, String> {
        if let Some(io) = &self.worker_io {
            let mut io = io.lock().map_err(|_| "worker bridge unavailable")?;
            serde_json::to_writer(&mut io.1, &json!({"tool":tool,"args":args})).map_err(|e| e.to_string())?;
            io.1.write_all(b"\n").map_err(|e| e.to_string())?;
            io.1.flush().map_err(|e| e.to_string())?;
            let mut line = String::new();
            io.0.read_line(&mut line).map_err(|e| e.to_string())?;
            return serde_json::from_str::<Result<String, String>>(&line).map_err(|e| e.to_string())?;
        }
        Err("bridge unavailable".to_owned())
    }
}

pub fn run_worker() -> Result<(), String> {
    // SAFETY: this runs before Boa is initialized in the isolated child process.
    unsafe {
        let mem = libc::rlimit { rlim_cur: 256 * 1024 * 1024, rlim_max: 256 * 1024 * 1024 };
        if libc::setrlimit(libc::RLIMIT_AS, &mem) != 0 { return Err("cannot set JS memory limit".into()); }
        let secs = std::env::var("DOGHOT_WORKER_CPU_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let cpu = libc::rlimit { rlim_cur: secs, rlim_max: secs.saturating_add(1) };
        if libc::setrlimit(libc::RLIMIT_CPU, &cpu) != 0 { return Err("cannot set JS CPU limit".into()); }
    }
    let mut input = String::new();
    BufReader::new(std::io::stdin()).read_line(&mut input).map_err(|e| e.to_string())?;
    let req: Value = serde_json::from_str(&input).map_err(|e| e.to_string())?;
    let bridge = ScriptBridge { worker_io: Some(Arc::new(std::sync::Mutex::new((BufReader::new(std::io::stdin()), std::io::stdout())))) };
    let result = super::js::eval_sync(bridge, req["code"].as_str().unwrap_or(""));
    serde_json::to_writer(std::io::stdout(), &result).map_err(|e| e.to_string())?;
    println!();
    Ok(())
}

pub async fn run_with_bridge(
    env: BridgeEnv,
    read_only_only: bool,
    limits: ScriptLimits,
    code: String,
) -> Result<String, String> {
    static SLOT: OnceLock<Arc<Semaphore>> = OnceLock::new();
    let _permit = SLOT.get_or_init(|| Arc::new(Semaphore::new(1))).clone().acquire_owned().await.map_err(|e| e.to_string())?;
    let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("js-worker").env("DOGHOT_WORKER_CPU_SECS", limits.timeout.as_secs().saturating_add(1).to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("worker stdin unavailable")?;
    let stdout = child.stdout.take().ok_or("worker stdout unavailable")?;
    stdin.write_all(serde_json::to_string(&json!({"code": code})).map_err(|e| e.to_string())?.as_bytes()).await.map_err(|e| e.to_string())?;
    stdin.write_all(b"\n").await.map_err(|e| e.to_string())?;
    let mut stdout = AsyncBufReader::new(stdout);
    let mut count = 0usize;
    let result = tokio::time::timeout(limits.timeout, async {
        loop {
            let mut line = String::new();
            stdout.read_line(&mut line).await.map_err(|e| e.to_string())?;
            if line.is_empty() { return Err("JS worker exited".to_owned()); }
            let msg: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if let Some(tool) = msg["tool"].as_str() {
                count += 1;
                let args = msg.get("args").cloned().unwrap_or(Value::Null);
                let res = if count > limits.max_calls { Err(format!("exceeded max {} tool calls", limits.max_calls)) } else if env.rfb.is_human_active() { Err("human_in_control".into()) } else if read_only_only && !READ_ONLY_TOOLS.contains(&tool) { Err("tool is not read-only".into()) } else { dispatch_internal(&env, tool, &args).await };
                stdin.write_all(serde_json::to_string(&res).map_err(|e| e.to_string())?.as_bytes()).await.map_err(|e| e.to_string())?;
                stdin.write_all(b"\n").await.map_err(|e| e.to_string())?;
            } else {
                let result: Result<String, String> = serde_json::from_value(msg).map_err(|e| e.to_string())?;
                let _ = child.wait().await;
                return result;
            }
        }
    }).await;
    match result {
        Ok(Ok(inner)) => inner.map(|s| cap_bytes(s, limits.max_output_bytes)),
        Ok(Err(e)) => Err(format!("script worker failed: {e}")),
        Err(_) => { let _ = child.kill().await; let _ = child.wait().await; Err(format!("script timed out after {}s", limits.timeout.as_secs())) },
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
