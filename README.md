<p align="center">
  <img src="docs/assets/doghot-logo.svg" width="112" alt="doghot mark: an inside-out hot dog printed like a two-colour riso sticker, sausage outside and bun inside">
</p>

<p align="center">
  <img src="docs/assets/hero.svg" width="100%" alt="Animated example: an agent runs one Code Mode turn in doghotbrowser. It opens quotes.example, types Acme Industries into the search field, clicks the ACME.EX option and reads US$ 141.44.">
</p>

<p align="center">
  <strong>doghotbrowser</strong> — a persistent, low-memory Chromium for AI agents, written in Rust.<br>
  Created by <a href="https://github.com/Wagustin">Wagustin</a>.<br>
  <strong>An MCP server with Code Mode:</strong> the agent writes one short script that runs several browser steps in a single call.<br>
  One daemon wraps a headful Chromium and a virtual display. The agent reads a text view of the page and acts through real X11 input; a person can take over from a browser tab.
</p>

<p align="center">
  <a href="https://github.com/Wagustin/doghotbrowser/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Wagustin/doghotbrowser/ci.yml?branch=main&style=flat-square&labelColor=1A1A1A&color=B5400F" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-Apache--2.0-1A1A1A?style=flat-square" alt="License: Apache-2.0">
  <img src="https://img.shields.io/badge/rust-stable-B5400F?style=flat-square" alt="Written in Rust">
  <img src="https://img.shields.io/badge/MCP-streamable%20HTTP-1A1A1A?style=flat-square" alt="MCP over streamable HTTP">
  <img src="https://img.shields.io/badge/status-stable-6B6964?style=flat-square" alt="Status: stable">
</p>

## Code Mode

One tool call per click means the model reads the history again at every step. With Code Mode the agent sends one script instead, so a multi-step task takes fewer round trips and spends fewer tokens. By default the MCP tool list has three entries: `searchTools`, `query` (read-only) and `execute`.

```js
doghot.navigate("https://example.com");
doghot.dismissPopups();
doghot.fill({ role: "combobox", name: "Search" }, "query");
doghot.click({ role: "option", text: "Result" }, { followTab: true });
return { url: doghot.url(), title: doghot.title(), md: doghot.read() };
```

`doghot.read()` returns the page as Markdown. `doghot.recipes.save(name, code, desc)` and `doghot.recipes.run(name, params)` store a flow for one-call reuse. With `DOGHOT_MODE=classic` the server lists one tool per action instead (`view`, `move`, `click`, `drag`, `scroll`, `type`, `key`, `wait`, `navigate`, `tabs`, `rest`, `secrets`, `dialog`, `upload`, `downloads`, `run`).

## What it is

`doghotbrowser` runs one Chromium per container, with a profile that persists under `/data`. Your MCP client talks to it over HTTP; there is no TCP debugging port and no extension.

- **Real input.** Mouse paths and typing are delivered through X11 (XTest), so pages see trusted events. Chromium runs with its own sandbox and without `--enable-automation`.
- **A text view first.** `view` returns the page as lines of `#id role "name" x,y,w,h`, in screen coordinates, so the agent can click what it reads. `view` with `mode: "screenshot"` returns a JPEG when pixels are needed.
- **Everyday web pages.** The view includes same-process frames; popups keep their opener; JavaScript dialogs are answered with `dialog`; files go in with `upload` and come out through `downloads`.
- **Blind credentials.** `secrets.fill` types a stored password on its exact origin without showing it to the model. With a Hermes vault, `scripts/doghot-guardar` adds new logins from stdin.
- **Embedded script engine.** Code Mode runs on Boa, a JavaScript engine written in Rust, in a separate worker process.
- **Rest levels.** After idle time the browser goes `active → light → deep`. In deep rest Chromium and Xvnc are stopped and start again on the next request; with `DOGHOT_REST_DEEP_MODE=pause` Chromium is only suspended and the virtual display keeps running.
- **Human takeover.** Open the viewer (noVNC) to solve a CAPTCHA or a 2FA prompt, then hand control back.

## Measured

<p align="center">
  <img src="docs/assets/benchmark.svg" width="100%" alt="Bar chart: on one Hermes task, a Selkies desktop took 124.0 s, 498.9k tokens, 15 calls and 535.9 MiB; doghotbrowser v0.4 took 47.2 s, 209.1k tokens, 7 calls and 165.6 MiB.">
</p>

One cold-start Hermes task (search for a company on a public stock-quote site and read its quote; names anonymized), one run per system on 2026-12-20. The Selkies run reached its 15-call limit without finishing; doghotbrowser finished. A single run is not a benchmark suite: treat the ratios as indicative. Full table and method: [bench/RESULTS.md](bench/RESULTS.md).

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

## Requirements

- Docker on one of these platforms:

| Platform | Image tag | Tested |
|---|---|---|
| Linux x86_64 | `v1.3.0` | Yes, in CI (Ubuntu 24.04) |
| Linux ARM64 (4 KiB pages) | `v1.3.0-multiarch` | Yes, in CI (Ubuntu 24.04): unit tests, image smoke test, RAM budget. Not the full e2e suite |
| Raspberry Pi (64-bit OS) | `v1.3.0-multiarch` | Not tested on the hardware |
| macOS, Docker Desktop, Apple Silicon | `v1.3.0-multiarch` | Not tested |
| macOS, Docker Desktop, Intel | `v1.3.0` | Not tested |
| Windows, Docker Desktop with WSL 2, x86_64 | `v1.3.0` | Not tested |

  "Not tested" means it uses the same Linux image and should work, but nobody has verified it. 32-bit ARM and Windows containers are not supported. Setup: [AGENTS.md](AGENTS.md#other-platforms).
- For remote help from a phone: `cloudflared` (or another TLS proxy). A fixed address also needs a Cloudflare account, a domain on Cloudflare and the tunnel credentials. Everything else works without them. Steps: [docs/CONFIG.md](docs/CONFIG.md#remote-help-viewer-experimental).

## Quick start

**Installing with an AI agent?** Give it this repository and point it to [AGENTS.md](AGENTS.md): step-by-step install, checks and MCP client setup.

```sh
git clone --branch v1.3.0 https://github.com/Wagustin/doghotbrowser.git
cd doghotbrowser
```

Then, from that directory (the seccomp profile lives in `docker/`):

```sh
umask 077
printf 'DOGHOT_TOKEN_AGENT=%s\nDOGHOT_TOKEN_HUMAN=%s\n' "$(openssl rand -hex 32)" "$(openssl rand -hex 32)" > .env
docker run -d --name doghot --restart unless-stopped \
  -p 127.0.0.1:7300:7300 -v doghot-data:/data \
  --shm-size=512m --cap-drop ALL --security-opt no-new-privileges \
  --security-opt seccomp="$PWD/docker/seccomp-doghot.json" \
  --env-file .env \
  ghcr.io/wagustin/doghotbrowser:v1.3.0
```

On ARM64, including Apple Silicon, use the tag `v1.3.0-multiarch`. For Windows PowerShell, see [AGENTS.md](AGENTS.md#windows).

If the image pull is refused, build the image from the release binary as described in [AGENTS.md](AGENTS.md#install).

- **Set both tokens.** The agent and human tokens must be distinct and at least 32 characters each; startup fails otherwise. `DOGHOT_INSECURE_DEV=1` skips that check but is only honoured when bound to `127.0.0.1`, and empty tokens never authenticate, so the API stays locked until real tokens are set.
- **Use the bundled seccomp profile.** `docker run` reads the profile from the directory you run it in, so a relative path only works from the repository root; `$PWD/docker/seccomp-doghot.json` makes that explicit. Compose resolves it relative to the compose file. Of the six seccomp/AppArmor combinations tested, the custom profile with AppArmor confinement is the least-privilege one where Chromium starts with its own sandbox; `seccomp=unconfined` also works but disables the seccomp filter entirely ([tests/image/SECURITY.md](tests/image/SECURITY.md)).
- **Viewer:** `http://127.0.0.1:7300/`. On a remote server, forward the port with `ssh -L 7300:127.0.0.1:7300 user@server`.
- **MCP:** `POST http://127.0.0.1:7300/mcp` with `Authorization: Bearer <agent-token>`. Claude Code and Hermes setup: [AGENTS.md](AGENTS.md#connect-your-mcp-client).
- **Health:** `/healthz` stays `200` even in deep rest; `/status` reports the rest level and memory counters.

## Security: what it does and does not do

- The browser's own UI is closed to the agent: policy blocks `file:`, `javascript:`, `chrome:`, `view-source:` and DevTools, since the agent's keyboard reaches the whole window.
- The navigation guard blocks non-web schemes and private or metadata IP addresses, both in requested URLs and in wherever the page ends up before its content is returned. Host names are resolved too. It does not filter subresources, iframes or screenshots, and a name that changes its address between the check and the request can slip through. Run doghot on its own Docker network with outbound traffic to private ranges blocked.
- `secrets.fill` fills a stored credential only on its exact origin, refuses targets inside frames, and redacts filled passwords from tool output. It cannot stop a compromised agent from using a site's own "show password" button and copying the value elsewhere, or from seeing it in a screenshot. Only store credentials you would accept losing to a compromised agent, never banking or primary email.
- The approval gate (off by default, `DOGHOT_GUARD_ACTIONS` / `DOGHOT_GUARD_DOMAINS`) is a speed bump for honest mistakes and simple injections, not a sandbox: labels come from the page. With a published viewer and a PIN, a guarded action returns at once and a person answers from their phone ([below](#approving-from-your-phone-experimental)); otherwise it holds the action queue until it is approved, denied or expires. Accepting a dialog, dropping onto a guarded element, Enter in a message box and access keys are checked too. Hermes vault items of kind `payment` always require approval.
- Recipes persist across sessions, so a prompt-injected agent can save one that a later session runs. Review `recipes.list` after untrusted browsing.
- Pages can download files without limit; put `/data` on a volume with a quota.
- `upload` accepts the file input, its button, or `file:N` (the Nth `input[type=file]` of the page; not inside iframes or shadow DOM).
- Never run the container with `--network host`: the virtual display accepts input from anything sharing its network namespace.
- Audit trail (`/audit`) redacts typed text and query parameters.
- Vault providers, first configured provider with the credential wins: `DOGHOT_VAULT_FILE` (plain or age-encrypted JSON; `DOGHOT_VAULT_AGE_KEY` for age), `DOGHOT_VAULT_CMD` (an external CLI such as `op`, `bw` or `pass`) and `DOGHOT_VAULT_HERMES_DIR` (Hermes Fernet vault, mounted read-only; `DOGHOT_VAULT_HERMES_ITEMS` allowlist).

Never expose the main port to the internet. The only part meant to be published is the optional remote help viewer, which has its own listener, one time codes and a closed door ([docs/CONFIG.md](docs/CONFIG.md#remote-help-viewer-experimental)).

## Configuration

Core environment variables — the service settings are also configurable via TOML, and [docs/CONFIG.md](docs/CONFIG.md) is the full reference for every `DOGHOT_*` variable (see also [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)):

- `DOGHOT_TOKEN_AGENT` / `DOGHOT_TOKEN_HUMAN` (aliases: `DOGHOT_AGENT_TOKEN`, `DOGHOT_HUMAN_TOKEN`)
- `DOGHOT_HTTP_ADDR` (alias: `DOGHOT_LISTEN`), `DOGHOT_WINDOW_SIZE` (default `1280x800`)
- `DOGHOT_PROFILE_DIR` (alias: `DOGHOT_PROFILE`), `DOGHOT_STATE_DIR`, `DOGHOT_RFB_SOCKET`, `DOGHOT_DISPLAY`, `DOGHOT_CHROMIUM`, `DOGHOT_WEB_DIR`
- `DOGHOT_LOW_MEMORY` (`true` default — trims background services, heap limit, cache, renderer limit, disables notifications/autoplay)
- `DOGHOT_DISABLE_GPU` (`false` default — set `true` where WebGL is not needed)
- `DOGHOT_ULTRA_COMPACT` (`false` default — runs the network service and GPU inside the browser process)
- `DOGHOT_MEMORY_MERGE` (`false` default — Linux `PR_SET_MEMORY_MERGE` KSM opt-in per Chromium process, best-effort)
- `DOGHOT_CHROMIUM_ARGS` (extra space-separated flags; sandbox/automation/headless/remote-debugging flags are filtered)
- `DOGHOT_HUMAN_PACE` (`fast` default, or `human`)
- `DOGHOT_REST_LIGHT_AFTER` (`5m`), `DOGHOT_REST_DEEP_AFTER` (`45m`), `DOGHOT_REST_PROPOSAL_TTL` (`60m`), `DOGHOT_REST_DEEP_MODE` (`hibernate` default, or `pause`)
- Navigation guard: `DOGHOT_ALLOW_DOMAINS`, `DOGHOT_BLOCK_DOMAINS` (CSV host lists), `DOGHOT_ALLOW_LOCAL` (permit private and loopback addresses; in the image, `file:` stays blocked by browser policy)
- Approvals: `DOGHOT_GUARD_ACTIONS`, `DOGHOT_GUARD_DOMAINS` (off by default), `DOGHOT_APPROVAL_TTL_SECS` (`45`, capped at `DOGHOT_SCRIPT_TIMEOUT_SECS` minus 10 s, at least 5 s)
- Remote viewer: `DOGHOT_VIEWER_ADDR`, `DOGHOT_VIEWER_URL`, `DOGHOT_VIEWER_PIN` (8 characters or more; needed to approve from the link)
- Vault: `DOGHOT_VAULT_FILE`, `DOGHOT_VAULT_AGE_KEY`, `DOGHOT_VAULT_CMD`, `DOGHOT_VAULT_HERMES_DIR`, `DOGHOT_VAULT_HERMES_ITEMS`
- Code Mode: `DOGHOT_MODE` (`code-js` default, or `classic`), `DOGHOT_MAX_SCRIPT_CALLS` (`32`), `DOGHOT_SCRIPT_TIMEOUT_SECS` (`60`), `DOGHOT_MAX_OUTPUT_BYTES` (`262144`)
- `DOGHOT_EPHEMERAL` (delete the profile's `Default` directory at startup), `DOGHOT_INSECURE_DEV` (skip token validation, localhost only)

## Asking a person for help (experimental)

<p align="center">
  <img src="docs/assets/handoff.svg" width="100%" alt="Animated example: the agent meets a CAPTCHA, sends a link and a one time code in the chat, the person enters the code on their phone, solves it and presses Done, and the agent continues on the same tab.">
</p>

When a CAPTCHA, a verification code or a payment needs a human, or a guarded action needs a yes, the agent calls `doghot.handoff(reason)`, sends you a link and a code that works once, and ends its turn. You open the link on your phone, paste the code, tap the screen and type as usual, press Done and reply in the chat; the agent continues on the same tab.

## Approving from your phone (experimental)

<p align="center">
  <img src="docs/assets/approve.svg" width="100%" alt="Animated example: the agent reaches a guarded Pay button and does not press it, sends a link, the person unlocks with a security key or a PIN on their phone, sees what would be pressed and a picture of the page, approves, and the agent presses it once.">
</p>

Turn the approval gate on (`DOGHOT_GUARD_ACTIONS`, `DOGHOT_GUARD_DOMAINS`), publish the viewer and set `DOGHOT_VIEWER_PIN`. A guarded click, key, typed line, drag or password fill then returns `approval_needed` instead of waiting. The agent sends you the link, you see what, where and a picture, and Approve or Reject. The approval lasts 10 minutes, works once, and is dropped if the agent does anything else, the page reloads or the button itself changes. Other text on the page, such as a total, is not checked. The PIN is what stops the agent from approving itself: set it yourself on the server and never send it in a chat. Details: [docs/CONFIG.md](docs/CONFIG.md#approvals).

**Security key instead of the code.** With a fixed address and the PIN set, sign in once with code and PIN and press *Create a security key*. From then on the link opens with Face ID, a fingerprint or a hardware key, with nothing to copy, and the code alone opens nothing. Another computer or phone gets its own key the same way, with a code from the agent and your PIN. Details and recovery: [docs/CONFIG.md](docs/CONFIG.md#security-key).

## Stability

From 1.0, during the 1.x series: the `doghot.*` script functions, the HTTP routes and token roles, the `DOGHOT_*` variables and the layout of `/data` only gain additions; anything deprecated keeps working until 2.0. Not covered: the text format of `view`, the audit record format, the popup and block heuristics, the viewer interface, and everything marked experimental.

Known limits: frames from other sites (CAPTCHAs, payment widgets) cannot be read, only seen in screenshots; without a published viewer and PIN, and inside frames from other sites, approvals wait at most 45 s; only Cloudflare style blocks are detected; deep rest restarts Chromium and loses half typed forms; Linux containers only (x86_64 and ARM64); Docker Desktop on macOS and Windows is untested.

## About

<p align="center">
  <img src="docs/assets/doghot-logo.svg" width="72" alt="doghot mark">
</p>

doghotbrowser grew out of a practical problem: agents need a browser that keeps its sessions, costs little memory and behaves like a person at the keyboard. It is an MCP server with Code Mode, so an agent can run a whole flow in one call. It is built and maintained by [Wagustin](https://github.com/Wagustin), in Rust, with AI coding agents doing part of the implementation under human review. The mark is a hot dog turned inside out: the *dog* is the shell and the bun is what it protects, just as the daemon wraps the browser.

Issues and pull requests are welcome.

## License

Apache-2.0. Copyright 2026 [Wagustin](https://github.com/Wagustin), the creator of doghotbrowser. See [LICENSE](LICENSE) and [NOTICE](NOTICE); redistributions must keep the notice. The name and logo are not covered by the license: see [TRADEMARKS.md](TRADEMARKS.md).
