use serde_json::{json, Value};

pub const CODE_TOOL_NAMES: [&str; 3] = ["searchTools", "query", "execute"];

pub fn code_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "searchTools",
            "description": "Discover doghotbrowser JS API signatures (TypeScript format) for query/execute.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {
                "type": "object",
                "properties": {"query": {"type": "string"}},
                "required": [],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "query",
            "description": "Run read-only JS in the embedded Boa sandbox (view, viewJson, tabs.list, secrets.list, rest.status, audit). Use return to emit compact output.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {
                "type": "object",
                "properties": {"code": {"type": "string"}},
                "required": ["code"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "execute",
            "description": "Run read+write JS in the embedded Boa sandbox to automate navigation, X11 mouse/keyboard, tabs, blind secrets.fill, and reset in one turn.",
            "annotations": {"destructiveHint": true},
            "inputSchema": {
                "type": "object",
                "properties": {"code": {"type": "string"}},
                "required": ["code"],
                "additionalProperties": false
            }
        }),
    ]
}
