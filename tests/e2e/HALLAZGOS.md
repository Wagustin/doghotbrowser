# Wave 8 findings

The MCP HTTP endpoint authenticates and parses tool calls, but the current
`view` implementation does not expose actionable element identifiers for the
synthetic page in this workflow reliably; additionally, `mcp::dispatch` alone
returns `accepted: <tool>` rather than executing anything. See
`crates/doghotd/src/mcp.rs` and `crates/doghotd/src/actions.rs`.

This workflow records the live HTTP result and keeps diagnostics as artifacts.
No service code was changed because wave 8 explicitly prohibits changes outside
the workflow, bench scripts, and e2e fixtures.
