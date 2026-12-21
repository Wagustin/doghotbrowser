<p align="center">
  <img src="docs/assets/doghot-logo.svg" width="112" alt="doghot mark: an inside-out hot dog printed like a two-colour riso sticker, sausage outside and bun inside">
</p>

<p align="center">
  <img src="docs/assets/hero.svg" width="100%" alt="Animated example: an agent runs one Code Mode turn in doghotbrowser. It opens quotes.example, types Acme Industries into the search field, clicks the ACME.LM option and reads US$ 141.44.">
</p>

<p align="center">
  <strong>doghotbrowser</strong> — a persistent, low-memory Chromium for AI agents, written in Rust.<br>
  One daemon wraps a headful Chromium and a virtual display. The agent reads a text view of the page and acts through real X11 input; a person can take over from a browser tab.
</p>

<p align="center">
  <a href="https://github.com/Wagustin/doghotbrowser/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Wagustin/doghotbrowser/ci.yml?branch=main&style=flat-square&labelColor=1A1A1A&color=B5400F" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-Apache--2.0-1A1A1A?style=flat-square" alt="License: Apache-2.0">
  <img src="https://img.shields.io/badge/rust-stable-B5400F?style=flat-square" alt="Written in Rust">
  <img src="https://img.shields.io/badge/MCP-streamable%20HTTP-1A1A1A?style=flat-square" alt="MCP over streamable HTTP">
  <img src="https://img.shields.io/badge/status-beta-6B6964?style=flat-square" alt="Status: beta">
</p>

## What it is

`doghotbrowser` runs one Chromium per container, with a profile that persists under `/data`. Your MCP client talks to it over HTTP; there is no TCP debugging port and no extension.

- **Real input.** Mouse paths and typing are delivered through X11 (XTest), so pages see trusted events. Chromium runs with its own sandbox and without `--enable-automation`.
- **A text view first.** `view` returns the page as lines of `#id role "name" x,y,w,h`, in screen coordinates, so the agent can click what it reads. `view` with `mode: "screenshot"` returns a JPEG when pixels are needed.
- **Code Mode.** An embedded Rust JavaScript engine (Boa) lets an agent run several steps in one turn: `query` is read-only, `execute` can act.
- **Rest levels.** After idle time the browser goes `active → light → deep`. In deep mode Chromium and Xvnc are stopped and wake on the next request.
- **Human takeover.** Open the viewer (noVNC) to solve a CAPTCHA or a 2FA prompt, then hand control back.

## Measured

<p align="center">
  <img src="docs/assets/benchmark.svg" width="100%" alt="Bar chart: on one Hermes task, a Selkies desktop took 124.0 s, 498.9k tokens, 15 calls and 535.9 MiB; doghotbrowser v0.4 took 47.2 s, 209.1k tokens, 7 calls and 165.6 MiB.">
</p>

One cold-start Hermes task (search “Acme Industries” on `quotes.example`, read `ACME.LM`), one run per system on 2026-12-20. The Selkies run reached its 15-call limit without finishing; doghotbrowser finished. A single run is not a benchmark suite: treat the ratios as indicative. Full table and method: [bench/RESULTS.md](bench/RESULTS.md).

| | Selkies desktop | doghotbrowser v0.4 |
|---|---:|---:|
| Wall-clock | 124.0 s (not finished) | 47.2 s |
| API calls | 15 | 7 |
| Total tokens | 498,852 | 209,094 |
| Container RAM | 274.6 → 535.9 MiB | 159.6 → 165.6 MiB |

## How it fits

<p align="center">
  <img src="docs/assets/architecture.svg" width="100%" alt="Diagram: the agent talks MCP over HTTP to doghotd, a Rust daemon in a non-root container. doghotd drives Chromium over a CDP pipe and real X11 input through Xvnc; the profile persists in /data/profile.">
</p>

## Code Mode

```js
doghot.navigate("https://example.com");
doghot.dismissPopups();
doghot.fill({ role: "combobox", name: "Search" }, "query");
doghot.click({ role: "option", text: "Result" }, { followTab: true });
return { url: doghot.url(), title: doghot.title(), md: doghot.read() };
```

`doghot.read()` returns the page as Markdown. `doghot.recipes.save(name, code, desc)` and `doghot.recipes.run(name, params)` store a flow for one-call reuse. The classic tools (`view`, `move`, `click`, `drag`, `scroll`, `type`, `key`, `wait`, `navigate`, `tabs`, `rest`, `secrets`) remain available.

## Quick start

```sh
docker run -d --name doghot \
  -p 127.0.0.1:7300:7300 -v doghot-data:/data \
  --shm-size=512m \
  --security-opt seccomp=unconfined \
  -e DOGHOT_TOKEN_AGENT='replace-with-agent-token' \
  -e DOGHOT_TOKEN_HUMAN='replace-with-human-token' \
  ghcr.io/wagustin/doghotbrowser:<tag>
```

- **Set both tokens.** Without a human token the viewer and approval endpoints are not protected.
- **`seccomp=unconfined`** is required today: of six seccomp and AppArmor combinations tested, it is the only one where Chromium starts with its own sandbox ([tests/image/SEGURIDAD.md](tests/image/SEGURIDAD.md)). A narrower profile is on the to-do list.
- **Viewer:** `http://127.0.0.1:7300/`. On a remote server, forward the port with `ssh -L 7300:127.0.0.1:7300 user@server`.
- **MCP:** `POST http://127.0.0.1:7300/mcp` with `Authorization: Bearer <agent-token>`.
- **Health:** `/healthz` stays `200` even in deep rest; `/status` reports the rest level and memory counters.

## Security: what it does and does not do

- Navigation guard: blocks non-web schemes and literal private or metadata IP addresses. It does not yet resolve hostnames, so a name that points at a private address is not caught.
- Audit trail (`/audit`) redacts typed text and query parameters.
- `secrets.fill` fills a stored credential only on its exact origin and masks `<input type="password">`. If a password is typed into a plain text field or the address bar, the agent can still read it back.
- Approval gate for sensitive actions through the viewer.
- Vault providers: `DOGHOT_VAULT_HERMES_DIR` (Hermes Fernet vault, mounted read-only), `DOGHOT_VAULT_FILE` (optional age key) and `DOGHOT_VAULT_CMD` (an external CLI such as `op`, `bw` or `pass`).

This is beta software and has had an internal security review with open findings. Do not expose it to the internet or to untrusted pages with real credentials.

## Configuration

Core environment variables (also configurable via TOML — see [docs/CONFIG.md](docs/CONFIG.md) and [docs/ARQUITECTURA.md](docs/ARQUITECTURA.md)):

- `DOGHOT_TOKEN_AGENT` / `DOGHOT_TOKEN_HUMAN` (aliases: `DOGHOT_AGENT_TOKEN`, `DOGHOT_HUMAN_TOKEN`)
- `DOGHOT_HTTP_ADDR` (alias: `DOGHOT_LISTEN`), `DOGHOT_WINDOW_SIZE` (default `1280x800`)
- `DOGHOT_PROFILE_DIR` (alias: `DOGHOT_PROFILE`), `DOGHOT_STATE_DIR`, `DOGHOT_RFB_SOCKET`, `DOGHOT_DISPLAY`, `DOGHOT_CHROMIUM`, `DOGHOT_WEB_DIR`
- `DOGHOT_LOW_MEMORY` (`true` default — trims background services, heap limit, cache, renderer limit, disables notifications/autoplay)
- `DOGHOT_DISABLE_GPU` (`false` default — set `true` where WebGL is not needed)
- `DOGHOT_ULTRA_COMPACT` (`false` default — enables `NetworkServiceInProcess2` and `--in-process-gpu` for lowest active RAM)
- `DOGHOT_MEMORY_MERGE` (`false` default — Linux `PR_SET_MEMORY_MERGE` KSM opt-in per Chromium process, best-effort)
- `DOGHOT_CHROMIUM_ARGS` (extra space-separated flags; sandbox/automation/headless/remote-debugging flags are filtered)
- `DOGHOT_HUMAN_PACE` (`fast` default, or `human`)
- `DOGHOT_REST_LIGHT_AFTER` (`5m`), `DOGHOT_REST_DEEP_AFTER` (`45m`), `DOGHOT_REST_PROPOSAL_TTL` (`60m`), `DOGHOT_REST_DEEP_MODE` (`hibernate` default, or `pause`)

## About

<p align="center">
  <img src="docs/assets/doghot-logo.svg" width="72" alt="doghot mark">
</p>

doghotbrowser grew out of a practical problem: agents need a browser that keeps its sessions, costs little memory and behaves like a person at the keyboard. It is built and maintained by [Wagustin](https://github.com/Wagustin), in Rust, with AI coding agents doing part of the implementation under human review. The mark is a hot dog turned inside out: the *dog* is the shell and the bun is what it protects, just as the daemon wraps the browser.

Issues and pull requests are welcome.

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
