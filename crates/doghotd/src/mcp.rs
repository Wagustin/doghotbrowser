use serde_json::{json, Value};

pub const TOOL_NAMES: [&str; 12] = [
    "view", "move", "click", "drag", "scroll", "type", "key", "wait", "navigate", "tabs", "rest",
    "secrets",
];

pub fn tools() -> Vec<Value> {
    let definitions = [
        (
            "view",
            json!({"mode":{"type":"string","enum":["full","delta","screenshot"]},"budget":{"type":"integer"}}),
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
            json!({"text":{"type":"string"},"wpm":{"type":"integer"}}),
            &["text"][..],
        ),
        ("key", json!({"combo":{"type":"string"}}), &["combo"][..]),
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
            json!({"operation":{"type":"string","enum":["list","fill"]},"id":{"type":"string"},"field":{"type":"string","enum":["username","password","totp"]}}),
            &["operation"][..],
        ),
    ];
    definitions.into_iter().map(|(name, properties, required)| json!({
        "name":name, "description":description(name),
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}
    })).collect()
}

fn description(name: &str) -> &'static str {
    match name {
        "view" => "Page view. Optional mode: \"full\" (default text view), \"delta\" (diff since last view), or \"screenshot\" (JPEG image). Optional budget caps character count. Coordinates are screen pixels.",
        "move" => "Move the real mouse to #id from the last view or x,y screen pixels.",
        "click" => "Move the real mouse along a human path and click. target is #id from the last view or x,y screen pixels.",
        "drag" => "Drag the real mouse from one #id or x,y screen-pixel target to another.",
        "scroll" => "Scroll the page; dy uses wheel notches, positive is down. Optional at is a #id or x,y screen-pixel target.",
        "type" => "Type text with the real keyboard into the focused element. Unicode is supported.",
        "key" => "Press a key combination such as Enter, ctrl+l, alt+Left, or shift+Tab.",
        "wait" => "Wait for a duration in milliseconds or until the requested page condition.",
        "navigate" => "Navigate the current tab to a URL.",
        "tabs" => "List tabs, activate a tab, or close a tab by index.",
        "rest" => "Check rest status or answer a pending proposal with keep or close.",
        "secrets" => "List safe credential metadata or blind-fill username/password/totp into the focused field when the active tab origin matches. Secrets are never returned.",
        _ => "",
    }
}

pub fn dispatch(request: &Value) -> Option<Value> {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let result = match request["method"].as_str().unwrap_or("") {
        "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{
            "protocolVersion":protocol_version(request),"capabilities":{"tools":{}},"serverInfo":{"name":"doghot","version":env!("CARGO_PKG_VERSION")}
        }}),
        "notifications/initialized" => return None,
        "ping" => json!({"jsonrpc":"2.0","id":id,"result":{}}),
        "tools/list" => json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools()}}),
        "tools/call" => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !TOOL_NAMES.contains(&name) {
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
    fn exact_tool_contract_and_schema_shape() {
        let listed = tools();
        assert_eq!(listed.len(), 12);
        assert_eq!(
            listed
                .iter()
                .map(|t| t["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            TOOL_NAMES
        );
        assert!(listed
            .iter()
            .all(|t| t["inputSchema"]["additionalProperties"] == false));
    }

    #[test]
    fn initialized_notification_has_no_response() {
        assert!(dispatch(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
    }

    #[test]
    fn initialize_negotiates_supported_protocol() {
        let response = dispatch(&json!({"id":1,"method":"initialize",
            "params":{"protocolVersion":"2025-11-25"}}))
        .unwrap();
        assert_eq!(
            response.pointer("/result/protocolVersion").unwrap(),
            "2025-11-25"
        );
    }

    #[test]
    fn view_schema_has_no_required_fields() {
        let view = tools().into_iter().find(|t| t["name"] == "view").unwrap();
        assert_eq!(view["inputSchema"]["required"], json!([]));
    }
}
