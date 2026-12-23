# Architecture

doghotbrowser keeps one visible Chromium for an agent. The container stores the
browser profile in `/data/profile` and runtime state in `/data/state`; the
`/data` volume keeps both across restarts.

## Processes

- `doghotd` is the Rust daemon (`doghot serve`). It loads `doghot.toml` if it
  exists, applies the environment overrides listed in [CONFIG.md](CONFIG.md)
  and serves HTTP on port 7300.
- It starts **Xvnc** on `DISPLAY=:0` (1280x800 by default) with its RFB socket
  at `DOGHOT_RFB_SOCKET` (`/data/state/rfb.sock` in the image). There is no
  window manager.
- It starts a **headful Chromium** on that display with the persistent profile
  and Chromium's own sandbox. If Chromium exits, it is restarted with an
  exponential backoff (1 s up to 32 s); after five exits in ten minutes a
  configured notifier is told.
- Chromium talks to the daemon over **CDP on a pipe**
  (`--remote-debugging-pipe`), not a TCP port. The daemon only sends methods
  on an allowlist; `Runtime.enable` is never called.
- `doghot-human` turns targets into mouse paths, typing plans and scroll bursts;
  `doghot-x11` delivers them through XTest and captures the screen through XShm,
  so pages receive trusted input events.
- Code Mode scripts run on Boa, an embedded JavaScript engine, in a separate
  worker process with CPU and memory limits.
- The viewer at `/` is a static page with noVNC and a sidebar for status, rest,
  proposals, approvals and takeover. The daemon proxies RFB over a WebSocket.

The image runs everything as UID 10001 under `tini`.

## HTTP routes

| Route | Token | Use |
| --- | --- | --- |
| `POST /mcp` | agent | MCP over streamable HTTP (JSON responses, no session id) |
| `GET /catalog`, `POST /query`, `POST /execute` | agent | Code Mode over plain HTTP, used by `scripts/doghot-run` |
| `GET /audit` | agent or human | Recent audit entries with typed text and query strings redacted |
| `GET /vnc` | human | RFB over WebSocket for the viewer |
| `POST /watch`, `/control`, `/release` | human | Watch, take and hand back control |
| `GET /approvals`, `POST /approve`, `/deny` | human | Approval gate |
| `POST /reset` | human | Reset tabs and cache to a blank page |
| `GET /healthz`, `GET /status` | none | Health of Xvnc, Chromium, the CDP pipe and the profile; rest level and memory counters |
| `GET /` and static files | none | Viewer |

The person sees and controls the whole display through noVNC. Physical input
from the viewer blocks agent actions for ten seconds, and only one person can
hold control at a time.

## Agent tools

With the default `DOGHOT_MODE=code-js`, `tools/list` returns three tools:
`searchTools` (the JavaScript API as TypeScript signatures), `query` (read-only
scripts) and `execute` (scripts that may act). With `DOGHOT_MODE=classic` it
returns one tool per action: `view`, `move`, `click`, `drag`, `scroll`, `type`,
`key`, `wait`, `navigate`, `tabs`, `rest`, `secrets`, `dialog`, `upload`,
`downloads` and `run`.

## Rest

After `DOGHOT_REST_LIGHT_AFTER` (5 min) of inactivity the browser enters light
rest; after `DOGHOT_REST_DEEP_AFTER` (45 min) it enters deep rest. In the default
`hibernate` mode Chromium and Xvnc are stopped and start again on the next
request; with `pause` Chromium is suspended with SIGSTOP and Xvnc keeps
running. Heavy background tabs can be proposed for closing; proposals appear in
the viewer and expire after `DOGHOT_REST_PROPOSAL_TTL`.

## Known limits

- The navigation guard resolves host names, but a name that changes its address
  between the check and the request can slip through, and subresources are not filtered.
- A headful browser with real input does not get past interactive challenges,
  IP blocks or site policies, and a site may still end a session while the
  browser rests.
- There are no `/cdp` or `/metrics` routes.
- Do not expose the HTTP port without a trusted network or a TLS proxy.
