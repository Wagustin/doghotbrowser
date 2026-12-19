# doghotbrowser

`doghotbrowser` is a lightweight persistent desktop for AI agents: a small Rust
daemon (`doghotd`) supervises headful Chromium + Xvnc, exposes fast MCP "eyes
and hands" tools, serves a human VNC viewer over WebSocket, and hibernates
Chromium cleanly when idle. Browser profile data persists under `/data`.

## Quick start

```sh
docker run -d --name doghot \
  -p 127.0.0.1:7300:7300 -v doghot-data:/data \
  --shm-size=512m \
  -e DOGHOT_TOKEN_AGENT='replace-with-agent-token' \
  -e DOGHOT_TOKEN_HUMAN='replace-with-human-token' \
  -e DOGHOT_LOW_MEMORY=1 \
  -e DOGHOT_REST_DEEP_MODE=hibernate \
  ghcr.io/wagustin/doghotbrowser:v0.1.0
```

Open `http://127.0.0.1:7300/` for the human viewer. Connect an MCP client to
`http://127.0.0.1:7300/mcp` with `Authorization: Bearer <agent-token>`.

## MCP tools (12)

- **Eyes:** `view` (`mode`: `"full"` default text view, `"delta"` diff since
  last view, `"screenshot"` JPEG image; optional `budget`).
- **Hands:** `move`, `click`, `drag`, `scroll`, `type`, `key`, `wait`,
  `navigate`, `tabs`, `rest`, `secrets`.
  Coordinate targets (`"x,y"`) skip extra snapshots; element IDs (`"#12"`) use
  the cached view before falling back to capture. Every action returns compact
  feedback with the pointer location.

## Configuration

Core variables (also configurable via TOML):

- `DOGHOT_TOKEN_AGENT` / `DOGHOT_TOKEN_HUMAN` (aliases: `DOGHOT_AGENT_TOKEN`, `DOGHOT_HUMAN_TOKEN`)
- `DOGHOT_HTTP_ADDR` (alias: `DOGHOT_LISTEN`), `DOGHOT_WINDOW_SIZE` (default `1280x800`)
- `DOGHOT_PROFILE_DIR` (alias: `DOGHOT_PROFILE`), `DOGHOT_STATE_DIR`, `DOGHOT_RFB_SOCKET`, `DOGHOT_DISPLAY`, `DOGHOT_CHROMIUM`, `DOGHOT_WEB_DIR`
- `DOGHOT_LOW_MEMORY` (`true` default — trims background services, heap limit, cache, renderer limit)
- `DOGHOT_DISABLE_GPU` (`false` default — set `true` where WebGL is not needed)
- `DOGHOT_ULTRA_COMPACT` (`false` default — enables `NetworkServiceInProcess2` and `--in-process-gpu` for lowest active RAM)
- `DOGHOT_MEMORY_MERGE` (`false` default — enables Linux `PR_SET_MEMORY_MERGE` KSM opt-in per Chromium process, best-effort)
- `DOGHOT_CHROMIUM_ARGS` (extra space-separated flags; sandbox/automation/headless/remote-debugging flags are filtered)
- `DOGHOT_HUMAN_PACE` (`fast` default, or `human`)
- `DOGHOT_REST_LIGHT_AFTER` (`5m`), `DOGHOT_REST_DEEP_AFTER` (`45m`), `DOGHOT_REST_PROPOSAL_TTL` (`60m`), `DOGHOT_REST_DEEP_MODE` (`hibernate` default, or `pause`)

`/status` exposes health, rest/hibernation state, and memory counters
(`rss_mb`, `pss_mb`, `cgroup_mb`, `process_count`). `/healthz` returns `200`
even during total hibernation (both Chromium and Xvnc stopped, `~4 MiB` idle RAM; `/mcp` and `/vnc` wake transparently).


## Secrets (Blind Origin-Locked Fill)

The `secrets` tool (`operation: "list" | "fill"`) lets agents authenticate
without ever reading secret values. Credentials are locked to exact canonical
origins (`https://host[:port]`); `about:`, `data:`, `file:`, `javascript:`, and
look-alike domains (e.g. `github.com.evil.com`) are rejected before touching X11.
`<input type="password">` values are masked as `••••••` in `view`.

Configure one or both providers:

- `DOGHOT_VAULT_FILE` (+ optional `DOGHOT_VAULT_AGE_KEY` for `.age` files
  decrypted in memory via `age -d`)
- `DOGHOT_VAULT_CMD` — external CLI adapter (1Password `op`, Bitwarden `bw`,
  `pass`, or an external vault) receiving `DOGHOT_VAULT_OP=list|get`,
  `DOGHOT_CREDENTIAL_ID`, and `DOGHOT_CREDENTIAL_FIELD`.

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
