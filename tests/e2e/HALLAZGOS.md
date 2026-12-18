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

First run (`gh workflow run it-8.yml --ref wave/fin-5`, run 50379159458, commit
63cc595): job red, `errors` empty, so every false below is a service result.

- true: `healthz`, `mcp_navigate`, `view`, `type`, `key`, `chromium_recovered`,
  `vnc_no_token_401`, `vnc_agent_403`, `vnc_human_101`, `viewer_page`.
- false: `view_has_textbox`, `typed_text_visible`, `click`, `click_hit_target`,
  `trusted_mouse_order`, `key_enter_submit`, `mcp_after_restart`,
  `mcp_python_client`.
- Observed: after `navigate` to the fixture, `view` returns only the header and
  `dlg none`, with no elements and no text blocks, for the full 10 s poll. The
  Chromium CDP handshake and the page attach succeed (`doghot.log`), so the gap
  is between the attached page and the DOM snapshot (crates/, owned by fin-1..4).
  Downstream checks fail because of it, not because of the script.
- PSS: active tree 580213 kB, after restart 584643 kB (`bench-out.json`).
- The official MCP client lists the 11 tools and then fails on `call_tool("view")`;
  the first run only showed the `ExceptionGroup` wrapper, so the client now
  flattens sub-exceptions for the next run.
- Later runs: 50379681622 (MCP client reports `CDP pipe failed: Broken pipe`
  after the restart, the same finding as below); 50380107240 and 50380554373 failed
  at `healthz` because the Chromium CDP `Browser.getVersion` handshake timed out at
  startup. That is a service startup race outside this brief; `errors` recorded it
  and no script exception occurred.
- Reference run 50381012208: after the forced Chromium kill, `chromium_recovered`
  is true, but every MCP call after the restart (`navigate`, `view`, and the
  official client's `view`) returns `CDP pipe failed: Broken pipe (os error 32)`.
  The service does not re-attach its CDP pipe to the replacement Chromium. This is
  the main service finding of fin-5 and belongs to the recovery work in crates/.
- Workflow name: GitHub keeps the old registered name "wave-9e end-to-end" for
  the workflow until the default branch carries the rename; the run itself is
  the `it-8.yml` file on wave/fin-5.
