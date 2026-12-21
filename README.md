<p align="center">
  <img src="docs/assets/hero.svg" alt="doghotbrowser — lightweight persistent Chromium desktop for AI agents, flipped inside out" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/Wagustin/doghotbrowser/actions/workflows/ci.yml"><img src="https://github.com/Wagustin/doghotbrowser/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/Wagustin/doghotbrowser/actions/workflows/it-8.yml"><img src="https://github.com/Wagustin/doghotbrowser/actions/workflows/it-8.yml/badge.svg" alt="e2e" /></a>
  <img src="https://img.shields.io/badge/Rust-pure%20daemon-F06A52?logo=rust&logoColor=white" alt="Pure Rust" />
  <img src="https://img.shields.io/badge/license-Apache--2.0-34D399" alt="Apache-2.0" />
</p>

---

<table>
  <tr>
    <td width="170" align="center">
      <img src="docs/assets/doghot-logo.svg" alt="doghot inverted hotdog mascot" width="150" />
    </td>
    <td>
      <h3>Why <em>doghot</em>?</h3>
      <p>
        Like our mascot — <strong>two grilled sausages cradling a toasted sesame bread roll</strong> —
        <code>doghotbrowser</code> flips the traditional AI-agent desktop inside out.
      </p>
      <p>
        Instead of burning 500+ MiB of RAM and 15 screenshot turns on a heavy VNC desktop, a tiny pure-Rust daemon
        (<code>doghotd</code>) wraps headful Chromium + Xvnc, embeds a <strong>Boa JS Code Mode</strong> sandbox,
        drives <strong>100% real X11 <code>isTrusted</code> input</strong>, guards every action with NOCA security
        controls, and hibernates cleanly down to <strong>~4 MiB idle</strong>. Browser state persists under <code>/data</code>.
      </p>
    </td>
  </tr>
</table>

## Architecture

<p align="center">
  <img src="docs/assets/architecture.svg" alt="doghotbrowser animated architecture diagram" width="100%" />
</p>

- **No window manager, no exposed VNC port, no TCP debugging port** — Chromium speaks CDP strictly over pipes (`fd 3/4`).
- **Real human hands** — `doghot-human` produces curved Fitts-law mouse paths, natural Unicode typing cadence, and smooth scrolls delivered via XTest.
- **Instant human takeover** — open `http://127.0.0.1:7300/` (over localhost or an SSH tunnel) to step in for CAPTCHAs or 2FA via noVNC.
- **Multi-stage hibernation** — transitions `Active → Light → Deep`, stopping Chromium and Xvnc transparently when idle and waking automatically on `/mcp` or `/vnc`.

## Benchmarks

<p align="center">
  <img src="docs/assets/benchmark.svg" alt="doghotbrowser vs Selkies animated benchmark chart" width="100%" />
</p>

Full cold-start Hermes (`muse-ember-1.1`) task on `perdata.site` → `SCCO.LM` (see [bench/RESULTS.md](bench/RESULTS.md)):

| Metric | Selkies (`agustin-agent-desktop`) | `doghotbrowser` v0.3 | **`doghotbrowser` v0.4** |
|---|---:|---:|---:|
| Status | `rc=1` (`15/15`) | `rc=0` | **`rc=0` (`completed`)** |
| Wall-clock | `124.02 s` | `67.37 s` (`-45.7%`) | **`47.19 s`** (**`-61.9%`**) |
| API calls | `15` | `9` (`-40.0%`) | **`7`** (**`0` manual `wait()`**) |
| Total tokens | `498,852` | `314,015` (`-37.1%`) | **`209,094`** (**`-58.1%`**) |
| Container RAM | `274.6 → 535.9 MiB` | `178.1 → 208.6 MiB` | **`159.6 → 165.6 MiB`** (**`3.24×` less**) |
| Saved recipe (`perdata_ticker`) | — | — | **`3.59 s` in 1 call** |

## Code Mode JS (v0.4.3)

Run multi-step workflows in a single turn inside the embedded pure-Rust Boa JS engine (`query` read-only / `execute` read-write), via MCP or the `doghot-run` wrapper:

```js
doghot.navigate("https://example.com");        // waits for load + JS hydration + title fallback
doghot.dismissPopups();                        // multi-pass cookie/modal dismiss + Escape fallback
doghot.fill({ role: "combobox", name: "Search" }, "query");
doghot.click({ role: "option", text: "Result" }, { followTab: true }); // auto-scroll + #google_vignette recovery
return { url: doghot.url(), title: doghot.title(), md: doghot.read() };
```

**Highlights shipped through v0.4.3:**
- **Smart auto-wait & JS hydration:** `navigate()` waits for `load` plus initial DOM hydration and falls back to target title when `<title>` paints late.
- **Popups & interstitials:** multi-pass `dismissPopups()` (2 passes + real X11 `Escape`), `aria-modal="true"` detection, `blocked: "cloudflare" | "vignette"`, and automatic `#google_vignette` recovery (`Escape → close button → direct href`).
- **Accurate visibility & page scope:** `overflow: hidden` / collapsed menus / `aria-hidden` / off-canvas drawers filtered out; `findAll()` searches full page by default (with `offscreen: true` and optional `{ scope: "viewport" }`); `find()` and `click()` fall back to full page and auto-scroll before clicking.
- **Clean Markdown `read()`:** merges inline `<a>`/`<strong>` inside `<p>`, strips soft hyphens and pre-`<h1>` header chrome on articles, groups multi-table rows `<tr>` into intact `| ... |` tables with bound `h2..h4` headings, and splits `<aside>` / right-rail widgets into `## Related / Sidebar`.
- **Saved recipes:** `doghot.recipes.save(name, code, desc)` / `doghot.recipes.run(name, params)` for repeatable 1-call flows.
- **Classic MCP tools (12) still supported:** `view` (`full`, `delta`, `screenshot`), `move`, `click`, `drag`, `scroll`, `type`, `key`, `wait`, `navigate`, `tabs`, `rest`, `secrets`.

## Quick Start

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

- **Human viewer (noVNC):** open `http://127.0.0.1:7300/` (for remote servers, forward via `ssh -L 7300:127.0.0.1:7300 user@server`).
- **MCP endpoint:** `POST http://127.0.0.1:7300/mcp` with `Authorization: Bearer <agent-token>`.
- **Status & health:** `/status` reports rest/hibernation state and memory counters (`rss_mb`, `pss_mb`, `cgroup_mb`, `process_count`); `/healthz` stays `200` even in total hibernation.

## Security & Blind Origin-Locked Vault

`doghotbrowser` enforces NOCA-inspired runtime guards so agents operate safely without ever reading raw credentials:

- **Anti-SSRF navigation guard** — rejects private/metadata IPs and non-web schemes (`file:`, `data:`, `javascript:`).
- **Secret-safe `/audit` trail** — redacts typed text, secrets, and query parameters.
- **Origin-locked blind fill (`secrets.fill`)** — locked to exact canonical origins (`https://host[:port]`); phishing look-alikes (`github.com.evil.com`) are blocked before touching X11, and `<input type="password">` renders as `••••••`.
- **Approval gate** — payment/sensitive actions can require explicit human approval via the viewer.

Configure one or more vault providers:

- **`DOGHOT_VAULT_HERMES_DIR`** — native pure-Rust reader for Hermes Fernet vaults (`vault.json.enc` + `vault.key` mounted `:ro`, AES-128-CBC + HMAC-SHA256, extended `totp` support).
- **`DOGHOT_VAULT_FILE`** (+ optional `DOGHOT_VAULT_AGE_KEY` for `.age` files decrypted in memory via `age -d`).
- **`DOGHOT_VAULT_CMD`** — external CLI adapter (1Password `op`, Bitwarden `bw`, `pass`) receiving `DOGHOT_VAULT_OP=list|get`, `DOGHOT_CREDENTIAL_ID`, and `DOGHOT_CREDENTIAL_FIELD`.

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

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
