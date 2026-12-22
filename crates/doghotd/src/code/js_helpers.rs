//! Helper utilities, bridge TLS, recipes object, and ES5 prelude for Boa JS Code Mode.
use super::bridge::ScriptBridge;
use boa_engine::{
    js_string, object::ObjectInitializer, Context, JsArgs, JsNativeError, JsObject, JsResult,
    JsValue, NativeFunction, Source,
};
use serde_json::{json, Value};
use std::cell::RefCell;

thread_local! {
    static ACTIVE_BRIDGE: RefCell<Option<ScriptBridge>> = const { RefCell::new(None) };
}

pub(super) struct BridgeGuard;
impl BridgeGuard {
    pub(super) fn install(bridge: ScriptBridge) -> Self {
        ACTIVE_BRIDGE.with(|s| *s.borrow_mut() = Some(bridge));
        Self
    }
}
impl Drop for BridgeGuard {
    fn drop(&mut self) {
        ACTIVE_BRIDGE.with(|s| *s.borrow_mut() = None);
    }
}

pub(super) fn call_raw(tool: &str, args: Value) -> JsResult<String> {
    let bridge = ACTIVE_BRIDGE
        .with(|s| s.borrow().clone())
        .ok_or_else(|| JsNativeError::error().with_message("doghot bridge inactive"))?;
    bridge
        .call(tool, args)
        .map_err(|e| JsNativeError::error().with_message(e).into())
}

pub(super) fn call_json_val(tool: &str, args: Value, ctx: &mut Context) -> JsResult<JsValue> {
    let raw = call_raw(tool, args)?;
    let trimmed = raw.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
            return JsValue::from_json(&parsed, ctx);
        }
    }
    Ok(JsValue::from(js_string!(raw)))
}

pub(super) fn arg_obj(val: Option<&JsValue>, ctx: &mut Context) -> JsResult<Value> {
    match val {
        None => Ok(json!({})),
        Some(v) if v.is_undefined() || v.is_null() => Ok(json!({})),
        Some(v) => v.to_json(ctx).map_err(|e| {
            JsNativeError::typ()
                .with_message(format!("bad args: {e}"))
                .into()
        }),
    }
}

pub(super) fn arg_locator(val: &JsValue, ctx: &mut Context) -> JsResult<Value> {
    if let Some(s) = val.as_string() {
        return Ok(json!({"text": s.to_std_string_escaped()}));
    }
    if val.is_undefined() || val.is_null() {
        return Ok(json!({}));
    }
    val.to_json(ctx).map_err(|e| {
        JsNativeError::typ()
            .with_message(format!("bad locator: {e}"))
            .into()
    })
}

pub(super) fn arg_locator_opts(
    val: &JsValue,
    opts: Option<&JsValue>,
    ctx: &mut Context,
) -> JsResult<Value> {
    let mut loc = arg_locator(val, ctx)?;
    if let Some(scope) = arg_obj(opts, ctx)?.get("scope").cloned() {
        if let Some(o) = loc.as_object_mut() {
            o.insert("scope".into(), scope);
        }
    }
    Ok(loc)
}

pub(super) fn arg_target(val: &JsValue) -> String {
    if let Some(n) = val.as_number() {
        format!("#{}", n as u64)
    } else if let Some(s) = val.as_string() {
        s.to_std_string_escaped()
    } else {
        String::new()
    }
}

pub(super) fn arg_str(val: &JsValue) -> String {
    val.as_string()
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default()
}

pub(super) fn target_into_args(val: &JsValue, args: &mut Value, ctx: &mut Context) -> JsResult<()> {
    let Some(o) = args.as_object_mut() else {
        return Ok(());
    };
    if val.is_object() {
        let loc = val
            .to_json(ctx)
            .map_err(|e| JsNativeError::typ().with_message(format!("bad locator: {e}")))?;
        o.insert("locator".into(), loc);
    } else {
        o.insert("target".into(), json!(arg_target(val)));
    }
    Ok(())
}

pub(super) fn build_recipes(ctx: &mut Context) -> JsObject {
    ObjectInitializer::new(ctx)
        .function(
            NativeFunction::from_fn_ptr(|_, _, c| call_json_val("recipes_list", json!({}), c)),
            js_string!("list"),
            0,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, _| {
                let raw = call_raw(
                    "recipes_get",
                    json!({"name": arg_str(a.get_or_undefined(0))}),
                )?;
                Ok(js_string!(raw).into())
            }),
            js_string!("get"),
            1,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, c| {
                call_json_val(
                    "recipes_save",
                    json!({
                        "name": arg_str(a.get_or_undefined(0)),
                        "code": arg_str(a.get_or_undefined(1)),
                        "desc": arg_str(a.get_or_undefined(2)),
                    }),
                    c,
                )
            }),
            js_string!("save"),
            3,
        )
        .function(
            NativeFunction::from_fn_ptr(|_, a, c| {
                call_json_val(
                    "recipes_delete",
                    json!({"name": arg_str(a.get_or_undefined(0))}),
                    c,
                )
            }),
            js_string!("delete"),
            1,
        )
        .build()
}

const PRELUDE: &str = r#"
doghot.try = function(fn) {
  try { return { ok: true, value: fn() }; }
  catch (e) { return { ok: false, error: String(e) }; }
};
doghot.recipes.run = function(name, params) {
  var src = doghot.recipes.get(name);
  return (new Function("params", src))(params || {});
};
doghot.clickByText = function(text, opts) {
  return doghot.click(Object.assign({ text: text }, opts || {}));
};
doghot.typeInto = function(target, text, opts) {
  return doghot.fill(target, text, opts);
};
doghot.waitForText = function(text, opts) {
  return doghot.waitFor({ text: text }, opts);
};
doghot.waitForElement = function(sel, opts) {
  return doghot.waitFor(sel, opts);
};
doghot.waitForNavigation = function(urlIncludes, opts) {
  return doghot.waitFor({ urlIncludes: urlIncludes || "" }, opts);
};
doghot.dismissPopups = function() { return doghot.dismissCookies(); };
(function () {
  function guard(target, path) {
    return new Proxy(target, { get: function (t, k) {
      if (typeof k !== "string" || k in t || k === "toJSON" || k === "then") return t[k];
      var start = k.toLowerCase().slice(0, 4);
      var near = Object.getOwnPropertyNames(t).filter(function (n) { return n.toLowerCase().indexOf(start) >= 0; });
      throw new TypeError(path + "." + k + " does not exist" +
        (near.length ? "; did you mean " + near.join(", ") + "?" : "") + " (searchTools lists the API)");
    } });
  }
  ["tabs", "secrets", "rest", "recipes"].forEach(function (n) { doghot[n] = guard(doghot[n], "doghot." + n); });
  doghot = guard(doghot, "doghot");
})();
"#;

pub(super) fn install_prelude(ctx: &mut Context) -> JsResult<()> {
    ctx.eval(Source::from_bytes(PRELUDE.as_bytes()))?;
    Ok(())
}
