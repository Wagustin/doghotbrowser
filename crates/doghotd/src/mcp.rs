use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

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

pub fn serve(address: &str) -> std::io::Result<()> {
    let listener = TcpListener::bind(address)?;
    for stream in listener.incoming().flatten() {
        let _ = serve_connection(stream);
    }
    Ok(())
}

fn serve_connection(mut stream: TcpStream) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    let split = loop {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            break bytes.len();
        }
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break index;
        }
    };
    let header_end = split.saturating_add(4);
    let headers = String::from_utf8_lossy(&bytes[..split]);
    let length = headers
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while bytes.len().saturating_sub(header_end) < length {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    let body = bytes
        .get(header_end..header_end.saturating_add(length))
        .unwrap_or_default();
    let response = serde_json::from_slice::<Value>(body)
        .map(|v| dispatch(&v))
        .unwrap_or_else(
            |_| json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}),
        );
    let payload = if response.is_null() {
        String::new()
    } else {
        response.to_string()
    };
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nMCP-Session-Id: doghot-local\r\nConnection: close\r\n\r\n{}", payload.len(), payload)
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
