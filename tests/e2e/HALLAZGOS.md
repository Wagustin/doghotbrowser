# Wave 9e findings

## Startup failure

The previous supervisor sent both Chromium and Xvnc stderr to `/dev/null`.
Consequently, a failed Chromium launch surfaced later as the unhelpful
`CDP response channel closed`. Both child stderr streams now flow into the
`doghot` log with process prefixes. Startup performs a `Browser.getVersion`
handshake before accepting service traffic and reports the CDP failure plus
diagnostic context.

## Ubuntu runner

Ubuntu 24.04 may deny Chromium's unprivileged user namespaces through
AppArmor. The integration job disables that kernel restriction for its runner
before starting Chromium; the service does not use `--no-sandbox`.
The job also avoids Ubuntu's `chromium` apt package, which can resolve to a
Snap launcher, and explicitly relies on the runner's `google-chrome-stable`.

## End-to-end coverage

The e2e script exercises health, navigation, text view, click, Unicode typing,
trusted mouse event ordering, forced Chromium termination/recovery, and PSS
collection for the doghot/Xvnc process trees. `bench-out.json` records each
check and the per-process PSS values; `doghot.log` contains child diagnostics.
The CI result will determine whether the CDP pipe handshake and interaction
checks pass with the runner's Chrome binary.

## X11 initialization

The first runner attempt passed AppArmor setup, found the runner Chrome binary,
and built the service, but doghot exited during X11 display connection with
`Permission denied`. The startup loop now retains the latest X11 error, detects
an early Xvnc exit, and identifies the display in its error. Xvnc is launched
with `-ac` because this service uses a private virtual display and relies on
local process access; its RFB endpoint remains Unix-socket-only and localhost.

The next run showed the actual `Permission denied` was not X11: the test
overrode `profile` but inherited the production `/data/state` default, which
the unprivileged Actions user cannot create. The fixture now puts both profile
and state below `/tmp`, and reports the doghot log if health never becomes
ready instead of issuing a misleading MCP request afterward.

With the writable state path, both Xvnc and Chrome start, but HTTP health still
does not appear within 45 seconds. Startup now logs each milestone and applies
10-second timeouts to the initial CDP calls so the next CI artifact identifies
the exact blocked phase rather than leaving only child-process output.

That trace showed `Browser.getVersion` timed out while Chrome remained alive.
The fd roles are now documented explicitly: Chromium reads commands from fd 3
and writes responses to fd 4; doghot writes to the first pipe and reads from
the second. The prior run with the opposite assignment also timed out, so the
next check retains the protocol's expected orientation while investigating
descriptor inheritance and Chrome's startup environment.

## fin-5: e2e estricta

What each check measures (`bench-out.json` `checks`):

- `healthz`: `/healthz` answers 200 within 45 s.
- `mcp_navigate`: MCP `navigate` to the fixture returns no error.
- `view`: MCP `view` returns non-empty text.
- `view_has_textbox`: the view contains `textbox "Mensaje"` within 10 s.
- `type`: MCP `type` of "hola ñandú" at 300 wpm succeeds.
- `typed_text_visible`: the Mensaje textbox value, or the last input event, is "hola ñandú".
- `click`: MCP `click` on the textbox id succeeds.
- `click_hit_target`: a mousedown event has `target: "message"`.
- `trusted_mouse_order`: the first mousemove precedes the first mousedown and every event has `trusted: true`.
- `key`: MCP `key` with `Enter` succeeds.
- `key_enter_submit`: a `submit` event is recorded.
- `chromium_recovered`: after SIGKILL of the root Chromium, a new Chromium process appears within 25 s.
- `mcp_after_restart`: within 30 s, `navigate` plus `view` shows the textbox again.
- `mcp_python_client`: `bench/mcp_client_check.py` (official `mcp` 2.3.0 client) lists 11 tools and calls `view`.
- `vnc_no_token_401`, `vnc_agent_403`, `vnc_human_101`: WebSocket upgrade on `/vnc` with no token, agent token and human token.
- `viewer_page`: `GET /` returns 200 with HTML.
- `pss_measured`: PSS was read for at least one process of the doghot/Xvnc trees.

Extra output: `latency_ms[tool]` (samples, p50, p95), `pss_active_kb_total` and
`pss_after_restart_kb_total`, `errors` (script exceptions per phase; must be empty).

First run: pending (filled in below after the wave/fin-5 run).
