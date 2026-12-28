//! Embedded pure-Rust Boa JavaScript runtime for Code Mode (`query` / `execute`).
use super::bridge::{run_with_bridge, BridgeEnv, ScriptBridge, ScriptLimits};
use super::js_helpers::{
    arg_locator_opts, arg_obj, arg_str, arg_target, build_recipes, call_json_val, call_raw,
    install_prelude, target_into_args, BridgeGuard,
};
use boa_engine::{
    js_string, object::ObjectInitializer, property::Attribute, Context, JsArgs, JsResult, JsValue,
    NativeFunction, Source,
};
use serde_json::json;

pub async fn run_script(env: BridgeEnv, read_only: bool, code: &str) -> Result<String, String> {
    let limits = ScriptLimits::from_env();
    run_with_bridge(env, read_only, limits, code.to_owned()).await
}

pub(super) fn eval_sync(bridge: ScriptBridge, code: &str) -> Result<String, String> {
    let _guard = BridgeGuard::install(bridge);
    let mut ctx = Context::default();
    ctx.runtime_limits_mut().set_loop_iteration_limit(100_000);
    ctx.runtime_limits_mut().set_recursion_limit(128);
    install_doghot_api(&mut ctx).map_err(|e| format!("init js api: {e}"))?;
    // Keep the caller's first line on line 1 so error positions match the script.
    let wrapped = format!(
        "(function() {{ var __r = (function() {{ {code}\n  }})();\n  if (__r === undefined) return \"ok (script returned nothing; end it with return to get data)\";\n  if (typeof __r === \"string\") return __r;\n  var __s = JSON.stringify(__r);\n  return __s === undefined ? \"ok\" : __s;\n}})()"
    );
    let value = ctx
        .eval(Source::from_bytes(wrapped.as_bytes()))
        .map_err(|e| explain(&format!("JS error: {e}"), code))?;
    if let Some(s) = value.as_string() {
        return Ok(s.to_std_string_escaped());
    }
    Ok("ok".into())
}

/// Adds what an agent needs to fix the two mistakes Boa reports too tersely.
fn explain(error: &str, code: &str) -> String {
    if error.contains("SyntaxError") && (code.contains("await") || code.contains("async")) {
        format!("{error} (the doghot API is synchronous: remove await and async)")
    } else if error.contains("not a callable function") {
        format!("{error} (check the method name with searchTools)")
    } else {
        error.to_owned()
    }
}

/// A tab is named by its position or its `targetId`; anything else is refused.
fn tab_id(value: &JsValue) -> serde_json::Value {
    if let Some(number) = value.as_number().filter(|n| *n >= 0.0 && n.fract() == 0.0) {
        return json!(number as u64);
    }
    value.as_string().map_or(
        serde_json::Value::Null,
        |s| json!(s.to_std_string_escaped()),
    )
}

fn install_doghot_api(ctx: &mut Context) -> JsResult<()> {
    let tabs = ObjectInitializer::new(ctx)
        .function(
            NativeFunction::from_fn_ptr(|_, _, c| call_json_val("tabs_list", json!({}), c)),
            js_string!("list"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, _| {
                Ok(js_string!(call_raw(
                    "tabs",
                    json!({"operation":"new","url":arg_str(a.get_or_undefined(0))})
                )?)
                .into())
            }),
            js_string!("new"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, _| {
                Ok(js_string!(call_raw(
                    "tabs",
                    json!({"operation":"activate","id":tab_id(a.get_or_undefined(0))})
                )?)
                .into())
            }),
            js_string!("activate"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, _| {
                Ok(js_string!(call_raw(
                    "tabs",
                    json!({"operation":"close","id":tab_id(a.get_or_undefined(0))})
                )?)
                .into())
            }),
            js_string!("close"),
            1,
        )
        .build();
    let secrets = ObjectInitializer::new(ctx)
        .function(
            NativeFunction::from_fn_ptr(|_, _, c| call_json_val("secrets_list", json!({}), c)),
            js_string!("list"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, _| {
                let field = a
                    .get(1)
                    .and_then(JsValue::as_string)
                    .map(|s| s.to_std_string_escaped())
                    .unwrap_or_else(|| "password".into());
                let target = a.get(2).and_then(JsValue::as_string).map(|s| s.to_std_string_escaped()).unwrap_or_default();
                Ok(js_string!(call_raw(
                    "secrets",
                    json!({"operation":"fill","id":arg_str(a.get_or_undefined(0)),"field":field,"target":target})
                )?)
                .into())
            }),
            js_string!("fill"),
            3,
        )
        .build();
    let rest = ObjectInitializer::new(ctx)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("rest_status", json!({}), c)), js_string!("status"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("rest", json!({"operation":"answer","id":arg_str(a.get_or_undefined(0)),"answer":arg_str(a.get_or_undefined(1))}))?).into())), js_string!("answer"), 2)
        .build();
    let recipes = build_recipes(ctx);
    let doghot = ObjectInitializer::new(ctx)
        .function(NativeFunction::from_fn_ptr(|_, a, c| Ok(js_string!(call_raw("view", arg_obj(a.first(), c)?)?).into())), js_string!("view"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, c| call_json_val("view_json", arg_obj(a.first(), c)?, c)), js_string!("viewJson"), 1)
        .function(NativeFunction::from_fn_ptr(|_, _, _| Ok(js_string!(call_raw("url", json!({}))?).into())), js_string!("url"), 0)
        .function(NativeFunction::from_fn_ptr(|_, _, _| Ok(js_string!(call_raw("title", json!({}))?).into())), js_string!("title"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, c| Ok(js_string!(call_raw("read", arg_obj(a.first(), c)?)?).into())), js_string!("read"), 1)
        .function(NativeFunction::from_fn_ptr(|_, a, c| call_json_val("find", arg_locator_opts(a.get_or_undefined(0), a.get(1), c)?, c)), js_string!("find"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| call_json_val("find_all", arg_locator_opts(a.get_or_undefined(0), a.get(1), c)?, c)), js_string!("findAll"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let cond = arg_obj(a.first(), c)?;
            let opts = arg_obj(a.get(1), c)?;
            let mut m = json!({"cond": cond});
            if let Some(t) = opts.get("timeout") { m["timeout"] = t.clone(); }
            call_json_val("wait_for", m, c)
        }), js_string!("waitFor"), 2)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("dismiss_cookies", json!({}), c)), js_string!("dismissCookies"), 0)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("audit_list", json!({}), c)), js_string!("audit"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, c| Ok(js_string!(call_raw(&arg_str(a.get_or_undefined(0)), arg_obj(a.get(1), c)?)?).into())), js_string!("call"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| call_json_val(&arg_str(a.get_or_undefined(0)), arg_obj(a.get(1), c)?, c)), js_string!("callJson"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let mut m = arg_obj(a.get(1), c)?;
            if !m.is_object() { m = json!({}); }
            if let Some(o) = m.as_object_mut() { o.insert("url".into(), json!(arg_str(a.get_or_undefined(0)))); }
            call_json_val("navigate", m, c)
        }), js_string!("navigate"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let mut m = arg_obj(a.get(1), c)?;
            if !m.is_object() { m = json!({}); }
            target_into_args(a.get_or_undefined(0), &mut m, c)?;
            call_json_val("click", m, c)
        }), js_string!("click"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let mut m = arg_obj(a.get(2), c)?;
            if !m.is_object() { m = json!({}); }
            target_into_args(a.get_or_undefined(0), &mut m, c)?;
            if let Some(o) = m.as_object_mut() { o.insert("text".into(), json!(arg_str(a.get_or_undefined(1)))); }
            call_json_val("fill", m, c)
        }), js_string!("fill"), 3)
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
        .function(NativeFunction::from_fn_ptr(|_, a, _| {
            let mut m = json!({"accept": a.get_or_undefined(0).to_boolean()});
            if let Some(t) = a.get(1).and_then(JsValue::as_string) {
                m["text"] = json!(t.to_std_string_escaped());
            }
            Ok(js_string!(call_raw("dialog", m)?).into())
        }), js_string!("dialog"), 2)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("upload", json!({"target":arg_target(a.get_or_undefined(0)),"path":arg_str(a.get_or_undefined(1))}))?).into())), js_string!("upload"), 2)
        .function(NativeFunction::from_fn_ptr(|_, _, c| call_json_val("downloads", json!({}), c)), js_string!("downloads"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, _| Ok(js_string!(call_raw("wait", json!({"ms":a.get_or_undefined(0).as_number().unwrap_or(500.0) as u64}))?).into())), js_string!("wait"), 1)
        .function(NativeFunction::from_fn_ptr(|_, _, _| Ok(js_string!(call_raw("reset", json!({}))?).into())), js_string!("reset"), 0)
        .function(NativeFunction::from_fn_ptr(|_, a, c| {
            let watch = match a.get(1).and_then(JsValue::as_object) {
                Some(options) => options.get(js_string!("watch"), c)?.to_boolean(),
                None => false,
            };
            call_json_val("handoff", json!({"reason": a.first().map(arg_str).unwrap_or_default(), "watch": watch}), c)
        }), js_string!("handoff"), 2)
        .property(js_string!("tabs"), tabs, Attribute::all())
        .property(js_string!("secrets"), secrets, Attribute::all())
        .property(js_string!("rest"), rest, Attribute::all())
        .property(js_string!("recipes"), recipes, Attribute::all())
        .build();
    ctx.register_global_property(js_string!("doghot"), doghot, Attribute::all())?;
    install_prelude(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boa_returns_json_and_stops_infinite_loops() {
        let out = eval_sync(ScriptBridge::noop(), "return { sum: 2 + 3, ok: true };");
        assert_eq!(out.unwrap(), r#"{"sum":5,"ok":true}"#);
        let looped = eval_sync(ScriptBridge::noop(), "while (true) {}");
        assert!(looped.is_err());
    }

    #[test]
    fn errors_carry_a_hint() {
        let call = eval_sync(ScriptBridge::noop(), "return doghot.nope();").unwrap_err();
        assert!(call.contains("searchTools"), "got: {call}");
        let wait = eval_sync(ScriptBridge::noop(), "return await doghot.url();").unwrap_err();
        assert!(wait.contains("synchronous"), "got: {wait}");
        let typo = eval_sync(ScriptBridge::noop(), "return doghot.viewJSON();").unwrap_err();
        assert!(
            typo.contains("did you mean") && typo.contains("viewJson"),
            "got: {typo}"
        );
        let comment = eval_sync(ScriptBridge::noop(), "return 1; // done").unwrap();
        assert_eq!(comment, "1");
    }

    #[test]
    fn boa_prelude_try_catches_errors() {
        let out = eval_sync(
            ScriptBridge::noop(),
            r#"return doghot.try(() => { throw new Error("boom"); });"#,
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap_or("").contains("boom"));
        let ok = eval_sync(ScriptBridge::noop(), "return doghot.try(() => 7);").unwrap();
        assert_eq!(ok, r#"{"ok":true,"value":7}"#);
    }

    #[test]
    fn boa_handles_undefined_properties_without_panicking() {
        let out = eval_sync(
            ScriptBridge::noop(),
            "return { id: 1, off: undefined, arr: [1, undefined] };",
        )
        .unwrap();
        assert!(out.contains("\"id\":1"), "got: {out}");
        assert!(out.contains("\"arr\":[1,null]"), "got: {out}");
        assert!(!out.contains("off"), "got: {out}");
    }
}
