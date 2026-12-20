//! Embedded pure-Rust Boa JavaScript runtime for Code Mode (`query` / `execute`).
use super::bridge::{run_with_bridge, BridgeEnv, ScriptBridge, ScriptLimits};
use boa_engine::{
    object::ObjectInitializer, property::Attribute, js_string, Context, JsArgs, JsNativeError,
    JsResult, JsValue, NativeFunction, Source,
};
use serde_json::{json, Value};
use std::cell::RefCell;

thread_local! {
    static ACTIVE_BRIDGE: RefCell<Option<ScriptBridge>> = const { RefCell::new(None) };
}

struct BridgeGuard;
impl BridgeGuard {
    fn install(bridge: ScriptBridge) -> Self {
        ACTIVE_BRIDGE.with(|s| *s.borrow_mut() = Some(bridge));
        Self
    }
}
impl Drop for BridgeGuard {
    fn drop(&mut self) {
        ACTIVE_BRIDGE.with(|s| *s.borrow_mut() = None);
    }
}

pub async fn run_script(env: BridgeEnv, read_only: bool, code: &str) -> Result<String, String> {
    let source = code.to_owned();
    let limits = ScriptLimits::from_env();
    run_with_bridge(env, read_only, limits, move |bridge, _| {
        eval_sync(bridge, &source)
    })
    .await
}

fn eval_sync(bridge: ScriptBridge, code: &str) -> Result<String, String> {
    let _guard = BridgeGuard::install(bridge);
    let mut ctx = Context::default();
    ctx.runtime_limits_mut().set_loop_iteration_limit(100_000);
    ctx.runtime_limits_mut().set_recursion_limit(128);
    install_doghot_api(&mut ctx).map_err(|e| format!("init js api: {e}"))?;
    let wrapped = format!("(function() {{\n{code}\n}})()");
    let value = ctx
        .eval(Source::from_bytes(wrapped.as_bytes()))
        .map_err(|e| format!("JS error: {e}"))?;
    if value.is_undefined() {
        return Ok("ok".into());
    }
    if let Some(s) = value.as_string() {
        return Ok(s.to_std_string_escaped());
    }
    let json_val = value
        .to_json(&mut ctx)
        .map_err(|e| format!("serialize result: {e}"))?;
    serde_json::to_string(&json_val).map_err(|e| e.to_string())
}

fn call_raw(tool: &str, args: Value) -> JsResult<String> {
    let bridge = ACTIVE_BRIDGE
        .with(|s| s.borrow().clone())
        .ok_or_else(|| JsNativeError::error().with_message("doghot bridge inactive"))?;
    bridge
        .call(tool, args)
        .map_err(|e| JsNativeError::error().with_message(e).into())
}

fn call_json_val(tool: &str, args: Value, ctx: &mut Context) -> JsResult<JsValue> {
    let raw = call_raw(tool, args)?;
    let trimmed = raw.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            return JsValue::from_json(&parsed, ctx);
        }
    }
    Ok(JsValue::from(js_string!(raw)))
}

fn arg_obj(val: Option<&JsValue>, ctx: &mut Context) -> JsResult<Value> {
    match val {
        None => Ok(json!({})),
        Some(v) if v.is_undefined() || v.is_null() => Ok(json!({})),
        Some(v) => v
            .to_json(ctx)
            .map_err(|e| JsNativeError::typ().with_message(format!("bad args: {e}")).into()),
    }
}

fn arg_target(val: &JsValue) -> String {
    if let Some(n) = val.as_number() {
        format!("#{}", n as u64)
    } else if let Some(s) = val.as_string() {
        s.to_std_string_escaped()
    } else {
        String::new()
    }
}

fn arg_str(val: &JsValue) -> String {
    val.as_string()
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default()
}

fn install_doghot_api(ctx: &mut Context) -> JsResult<()> {
    let tabs = ObjectInitializer::new(ctx)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("tabs_list", json!({}), c)), js_string!("list"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("tabs", json!({"operation":"new","url":arg_str(a.get_or_undefined(0))}))?).into())), js_string!("new"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("tabs", json!({"operation":"activate","id":a.get_or_undefined(0).as_number().unwrap_or(0.0) as u64}))?).into())), js_string!("activate"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("tabs", json!({"operation":"close","id":a.get_or_undefined(0).as_number().unwrap_or(0.0) as u64}))?).into())), js_string!("close"), 1)
        .build();
    let secrets = ObjectInitializer::new(ctx)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("secrets_list", json!({}), c)), js_string!("list"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, _| {
            let field = a.get(1).and_then(JsValue::as_string).map(|s| s.to_std_string_escaped()).unwrap_or_else(|| "password".into());
            Ok(js_string!(call_raw("secrets", json!({"operation":"fill","id":arg_str(a.get_or_undefined(0)),"field":field}))?).into())
        }), js_string!("fill"), 2)
        .build();
    let rest = ObjectInitializer::new(ctx)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("rest_status", json!({}), c)), js_string!("status"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("rest", json!({"operation":"answer","id":arg_str(a.get_or_undefined(0)),"answer":arg_str(a.get_or_undefined(1))}))?).into())), js_string!("answer"), 2)
        .build();
    let doghot = ObjectInitializer::new(ctx)
        .function(NativeFunction::from_fn_ptr(|_, a, c| Ok(js_string!(call_raw("view", arg_obj(a.first(), c)?)?).into())), js_string!("view"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, c| call_json_val("view_json", arg_obj(a.first(), c)?, c)), js_string!("viewJson"), 1)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("audit_list", json!({}), c)), js_string!("audit"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, c| Ok(js_string!(call_raw(&arg_str(a.get_or_undefined(0)), arg_obj(a.get(1), c)?)?).into())), js_string!("call"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| call_json_val(&arg_str(a.get_or_undefined(0)), arg_obj(a.get(1), c)?, c)), js_string!("callJson"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("navigate", json!({"url":arg_str(a.get_or_undefined(0))}))?).into())), js_string!("navigate"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let mut m = arg_obj(a.get(1), c)?;
            if let Some(o) = m.as_object_mut() { o.insert("target".into(), json!(arg_target(a.get_or_undefined(0)))); }
            Ok(js_string!(call_raw("click", m)?).into())
        }), js_string!("click"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("move", json!({"target":arg_target(a.get_or_undefined(0))}))?).into())), js_string!("move"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("drag", json!({"from":arg_target(a.get_or_undefined(0)),"to":arg_target(a.get_or_undefined(1)),"hold_ms":a.get(2).and_then(JsValue::as_number).unwrap_or(80.0) as u64}))?).into())), js_string!("drag"), 3)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let mut m = arg_obj(a.get(1), c)?;
            if let Some(o) = m.as_object_mut() { o.insert("dy".into(), json!(a.get_or_undefined(0).as_number().unwrap_or(0.0) as i32)); }
            Ok(js_string!(call_raw("scroll", m)?).into())
        }), js_string!("scroll"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let mut m = arg_obj(a.get(1), c)?;
            if let Some(o) = m.as_object_mut() { o.insert("text".into(), json!(arg_str(a.get_or_undefined(0)))); }
            Ok(js_string!(call_raw("type", m)?).into())
        }), js_string!("type"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("key", json!({"combo":arg_str(a.get_or_undefined(0))}))?).into())), js_string!("key"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("wait", json!({"ms":a.get_or_undefined(0).as_number().unwrap_or(500.0) as u64}))?).into())), js_string!("wait"), 1)
        .function(NativeFunction::from_fn_ptr(|_, _, _| Ok(js_string!(call_raw("reset", json!({}))?).into())), js_string!("reset"), 0)
        .property(js_string!("tabs"), tabs, Attribute::all())
        .property(js_string!("secrets"), secrets, Attribute::all())
        .property(js_string!("rest"), rest, Attribute::all())
        .build();
    ctx.register_global_property(js_string!("doghot"), doghot, Attribute::all())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boa_returns_json_and_stops_infinite_loops() {
        let out = eval_sync(ScriptBridge::noop(), "return { sum: 2 + 3, ok: true };");
        assert_eq!(out.unwrap(), r#"{"ok":true,"sum":5}"#);
        let looped = eval_sync(ScriptBridge::noop(), "while (true) {}");
        assert!(looped.is_err());
    }
}
