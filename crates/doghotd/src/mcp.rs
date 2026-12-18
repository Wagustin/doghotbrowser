use serde_json::{json, Value};

pub const TOOL_NAMES: [&str; 11] = [
    "view", "move", "click", "drag", "scroll", "type", "key", "wait", "navigate", "tabs", "rest",
];

pub fn tools() -> Vec<Value> {
    let definitions = [
        (
            "view",
            json!({"mode":{"type":"string"},"budget":{"type":"integer"}}),
            &["mode", "budget"][..],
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
    ];
    definitions.into_iter().map(|(name, properties, required)| json!({
        "name":name, "description":format!("{name} browser action"),
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}
    })).collect()
}

pub fn dispatch(request: &Value) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    match request["method"].as_str().unwrap_or("") {
        "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{
            "protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"doghot","version":env!("CARGO_PKG_VERSION")}
        }}),
        "notifications/initialized" => Value::Null,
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_tool_contract_and_schema_shape() {
        let listed = tools();
        assert_eq!(listed.len(), 11);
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
}
