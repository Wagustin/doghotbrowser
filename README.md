# doghotbrowser

doghotbrowser runs a persistent, visible Chromium desktop for an AI agent.
The Rust daemon supervises Chromium and Xvnc, exposes MCP actions, and serves a
browser-based VNC viewer. Browser profile data persists under `/data`.

## Run

Create agent and human bearer tokens, then start the published image:

```sh
docker run -d --name doghot \
  -p 7300:7300 -v doghot-data:/data \
  -e DOGHOT_AGENT_TOKEN='replace-with-agent-token' \
  -e DOGHOT_HUMAN_TOKEN='replace-with-human-token' \
  ghcr.io/wagustin/doghotbrowser:v0.0.1
```

Open `http://localhost:7300/` for the viewer. Connect an MCP client to
`http://localhost:7300/mcp` with `Authorization: Bearer <agent-token>`.
Keep the human token private; the viewer uses it to take control.

## MCP tools

The server lists 11 tools: `view`, `move`, `click`, `drag`, `scroll`, `type`,
`key`, `wait`, `navigate`, `tabs`, and `rest`. Input and output behavior is
still evolving; see [Architecture](docs/ARQUITECTURA.md) for implemented limits.

## Configuration and limits

`DOGHOT_AGENT_TOKEN` and `DOGHOT_HUMAN_TOKEN` authenticate agent and viewer.
`DOGHOT_PROFILE`, `DOGHOT_CHROMIUM`, `DOGHOT_DISPLAY`, and `DOGHOT_LISTEN`
override daemon settings. The image also defines `DOGHOT_SCREEN`,
`DOGHOT_HTTP_ADDR`, `DOGHOT_DATA_DIR`, `DOGHOT_PROFILE_DIR`, and
`DOGHOT_STATE_DIR`; these image variables do not all configure the daemon
(`DOGHOT_LISTEN` controls its HTTP bind). `DOGHOT_RFB_SOCKET` selects the VNC
socket; `DOGHOT_WEB_DIR` selects static viewer files.

This is an early-stage service: tabs/rest expose only partial behavior, no
`/cdp` endpoint or `/metrics` route is currently implemented, and WebGL,
interactive anti-bot challenges, site policies, and server-side session
timeouts remain outside its guarantees. Protect port 7300; use a trusted
network or TLS-terminating proxy rather than exposing it directly.

## v0.1.0

Included: a persistent headful Chromium with a fixed profile, driven over a CDP
pipe; human-like mouse and keyboard through X11 (XTest) with a screen-space text
view of the page; 11 MCP tools (view, move, click, drag, scroll, type, key,
wait, navigate, tabs, rest); rest levels (active, light, deep); a VNC viewer
over WebSocket with separate human and agent tokens; a hardened runtime image
(see tests/image/SEGURIDAD.md) and a signed release workflow.

Not included yet: cgroup freezing, memory reclaim, accessibility-tree view and
audio. Known limit: with no window manager, click a field before typing so the
page has keyboard focus.
