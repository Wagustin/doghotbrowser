use crate::code::ServerMode;
use serde_json::{json, Value};

#[path = "mcp_code.rs"]
mod mcp_code;
pub use mcp_code::{code_tools, CODE_TOOL_NAMES};

pub const TOOL_NAMES: [&str; 16] = [
    "view",
    "move",
    "click",
    "drag",
    "scroll",
    "type",
    "key",
    "dialog",
    "wait",
    "navigate",
    "tabs",
    "rest",
    "secrets",
    "upload",
    "downloads",
    "run",
];

pub fn tools_for_mode(mode: ServerMode) -> Vec<Value> {
    match mode {
        ServerMode::CodeJs => code_tools(),
        ServerMode::Classic => tools(),
    }
}

/// Code Mode serves only the tools it lists, plus `view`, the one way to get a
/// screenshot because script results are text.
pub fn callable_in(mode: ServerMode, name: &str) -> bool {
    match mode {
        ServerMode::CodeJs => CODE_TOOL_NAMES.contains(&name) || name == "view",
        ServerMode::Classic => TOOL_NAMES.contains(&name) || CODE_TOOL_NAMES.contains(&name),
    }
}

pub fn tools() -> Vec<Value> {
    let definitions = [
        (
            "view",
            json!({"mode":{"type":"string","enum":["full","compact","delta","screenshot"]},"budget":{"type":"integer"}}),
            &[][..],
        ),
        ("move", json!({"target":{"type":"string"}}), &["target"][..]),
        (
            "click",
            json!({"target":{"type":"string"},"button":{"type":"string"},"count":{"type":"integer"}}),
            &["target"][..],
        ),
        (
            "drag",
            json!({"from":{"type":"string"},"to":{"type":"string"},"hold_ms":{"type":"integer"}}),
            &["from", "to"][..],
        ),
        (
            "scroll",
            json!({"dy":{"type":"integer"},"dx":{"type":"integer"},"at":{"type":"string"}}),
            &["dy"][..],
        ),
        (
            "type",
            json!({"text":{"type":"string"},"wpm":{"type":"integer"},"clear":{"type":"boolean"}}),
            &["text"][..],
        ),
        ("key", json!({"combo":{"type":"string"}}), &["combo"][..]),
        (
            "dialog",
            json!({"accept":{"type":"boolean"},"text":{"type":"string"}}),
            &["accept"][..],
        ),
        (
            "wait",
            json!({"ms":{"type":"integer"},"until":{"type":"string"}}),
            &[][..],
        ),
        (
            "navigate",
            json!({"url":{"type":"string"},"fast":{"type":"boolean"}}),
            &["url"][..],
        ),
        (
            "tabs",
            json!({"operation":{"type":"string"},"id":{"type":"integer"},"url":{"type":"string"}}),
            &["operation"][..],
        ),
        (
            "rest",
            json!({"operation":{"type":"string"},"id":{"type":"string"},"answer":{"type":"string"}}),
            &["operation"][..],
        ),
        (
            "secrets",
            json!({"operation":{"type":"string","enum":["list","fill"]},"id":{"type":"string"},"field":{"type":"string","enum":["username","password","totp"]},"target":{"type":"string","description":"View element id to fill"}}),
            &["operation"][..],
        ),
        (
            "upload",
            json!({"target":{"type":"string","description":"View element id of the input[type=file]"},"path":{"type":"string","description":"File inside the upload dir (DOGHOT_UPLOAD_DIR)"}}),
            &["target", "path"][..],
        ),
        ("downloads", json!({}), &[][..]),
        (
            "run",
            json!({"steps":{"type":"array","items":{"type":"object","properties":{"tool":{"type":"string"},"args":{"type":"object"}},"required":["tool"],"additionalProperties":false}},"stop_on_error":{"type":"boolean"},"stop_on_dialog":{"type":"boolean"},"return_mode":{"type":"string","enum":["last","all"]}}),
            &["steps"][..],
        ),
    ];
    definitions.into_iter().map(|(name, properties, required)| json!({
        "name":name, "description":description(name),
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}
    })).collect()
}

fn description(name: &str) -> &'static str {
    match name {
        "view" => "Page view: full, compact, delta, or screenshot. Optional budget caps chars.",
        "move" => "Move the real mouse to #id or x,y screen pixels.",
        "click" => "Move the real mouse along a human path and click #id or x,y.",
        "drag" => "Drag the real mouse from one #id or x,y target to another.",
        "scroll" => "Scroll the page (|dy|>30 pixels, else wheel notches).",
        "type" => "Type Unicode text with the real keyboard. Optional clear=true.",
        "key" => "Press a key combo such as Enter, ctrl+l, alt+Left, or shift+Tab.",
        "dialog" => {
            "Accept or dismiss an open JavaScript dialog (alert, confirm, prompt, beforeunload)."
        }
        "wait" => "Wait ms milliseconds.",
        "navigate" => "Navigate the current tab to a URL (anti-SSRF guarded).",
        "tabs" => "List, open (new), activate, or close tabs by index.",
        "rest" => "Check rest status or answer a pending proposal.",
        "secrets" => "List metadata or blind-fill origin-locked credentials.",
        "upload" => "Attach a file from the upload dir to the input[type=file] element under #id.",
        "downloads" => "List name and size of files in the download dir.",
        "run" => "Execute 1-20 tool steps in one turn.",
        _ => "",
    }
}

pub fn dispatch_with_mode(request: &Value, mode: ServerMode) -> Option<Value> {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let result = match request["method"].as_str().unwrap_or("") {
        "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{
            "protocolVersion":protocol_version(request),"capabilities":{"tools":{}},"serverInfo":{"name":"doghot","version":env!("CARGO_PKG_VERSION")}
        }}),
        "notifications/initialized" => return None,
        "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
        "tools/list" => json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools_for_mode(mode)}}),
        "tools/call" => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !TOOL_NAMES.contains(&name) && !CODE_TOOL_NAMES.contains(&name) {
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"unknown tool"}})
            } else {
                json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":format!("accepted: {name}")}]}})
            }
        }
        _ => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"method not found"}}),
    };
    Some(result)
}

fn protocol_version(request: &Value) -> &'static str {
    match request
        .pointer("/params/protocolVersion")
        .and_then(Value::as_str)
    {
        Some("2025-03-26") => "2025-03-26",
        Some("2025-06-18") => "2025-06-18",
        Some("2025-11-25") => "2025-11-25",
        _ => "2025-03-26",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_tool_contracts_for_classic_and_code_mode() {
        let classic = tools();
        assert_eq!(classic.len(), 16);
        assert!(classic
            .iter()
            .all(|t| t["inputSchema"]["additionalProperties"] == false));
        let coded = code_tools();
        assert_eq!(
            coded
                .iter()
                .map(|t| t["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            CODE_TOOL_NAMES
        );
    }

    #[test]
    fn code_mode_rejects_unlisted_tools_except_view() {
        assert!(callable_in(ServerMode::CodeJs, "execute"));
        assert!(callable_in(ServerMode::CodeJs, "view"));
        assert!(!callable_in(ServerMode::CodeJs, "navigate"));
        assert!(callable_in(ServerMode::Classic, "navigate"));
    }

    #[test]
    fn initialize_and_notifications_work() {
        assert!(dispatch_with_mode(
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            ServerMode::CodeJs
        )
        .is_none());
        let r = dispatch_with_mode(
            &json!({"id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
            ServerMode::CodeJs,
        )
        .unwrap();
        assert_eq!(r.pointer("/result/protocolVersion").unwrap(), "2025-11-25");
    }
}
