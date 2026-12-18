# Configuration

`doghot serve --config path/to/doghot.toml` loads settings from TOML. If the
file does not exist, the built-in defaults are used; other file errors fail
startup. Environment variables override TOML, and TOML overrides defaults.
Unknown TOML keys are rejected.

```toml
http_addr = "0.0.0.0:7300"
profile_dir = "/data/profile"
state_dir = "/data/state"
agent_token = "replace-me"
human_token = "replace-me-too"
window_size = "1280x800"

[rest]
light_after = "5m"
deep_after = "45m"
```

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_HTTP_ADDR` | `http_addr` | `0.0.0.0:7300` | HTTP bind address |
| `DOGHOT_TOKEN_AGENT` | `agent_token` | empty | Bearer token for agent requests |
| `DOGHOT_TOKEN_HUMAN` | `human_token` | empty | Bearer token for human access |
| `DOGHOT_PROFILE_DIR` | `profile_dir` | `/data/profile` | Persistent Chromium profile |
| `DOGHOT_STATE_DIR` | `state_dir` | `/data/state` | Runtime state directory |
| `DOGHOT_REST_LIGHT_AFTER` | `rest.light_after` | `5m` | Idle time before light rest |
| `DOGHOT_REST_DEEP_AFTER` | `rest.deep_after` | `45m` | Idle time before deep rest |
| `DOGHOT_WINDOW_SIZE` | `window_size` | `1280x800` | X/Chromium dimensions, `WIDTHxHEIGHT` |

Other service options can be set in TOML: `chromium`, `display`, and `socket`.
The earlier `DOGHOT_PROFILE` and `DOGHOT_LISTEN` variables remain supported as
compatibility aliases; `DOGHOT_CHROMIUM` and `DOGHOT_DISPLAY` are also retained.
New variable names take precedence over those aliases. `DOGHOT_RFB_SOCKET`,
`DOGHOT_AGENT_TOKEN`, and `DOGHOT_HUMAN_TOKEN` also remain compatibility aliases.

Rest options beyond the two environment-overridable durations are configured
under `[rest]`: `propose_after_tab_idle`, `proposal_ttl`, `default_action`,
`heavy_bg_mb`, `heavy_bg_for`, `kill_tab_mb`, and `keep_origins`.
