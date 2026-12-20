# doghotbrowser — Benchmark Results (Hermes on `wagus-server`)

Task: open `https://perdata.site`, dismiss cookie banner, search `"Southern Copper"`, open `SCCO.LM`, extract company/ticker, price, daily variation, annual range, and final URL. Model: `muse-ember-1.1` (same task & prompt structure, cold start, no pre-saved recipe).

| Metric | Selkies (`agustin-agent-desktop`) | `doghotbrowser` v0.3 Code Mode | `doghotbrowser` v0.4 Ergonomics |
|---|---:|---:|---:|
| Status | `rc=1` (`max_iterations_reached(15/15)`) | `rc=0` (`completed=true`) | `rc=0` (`completed=true`) |
| Wall-clock | `124.02 s` | `67.37 s` (`-45.7%` vs Selkies) | **`47.19 s`** (`-61.9%` vs Selkies, `-30.0%` vs v0.3) |
| API calls | `15` | `9` (`-40.0%` vs Selkies) | **`7`** (`6` tool calls, **`0` manual `wait()`**, `-53.3%` vs Selkies) |
| Total tokens | `498,852` (in `495,399` / out `3,453`) | `314,015` (in `308,552` / out `5,463`, `-37.1%`) | **`209,094`** (in `205,148` / out `3,946`, **`-58.1%` vs Selkies, `-33.4%` vs v0.3**) |
| Container RAM | `274.6 → 535.9 MiB` (`+261.3 MiB`) | `178.1 → 208.6 MiB` (`+30.5 MiB`, `2.57×` less) | **`159.6 → 165.6 MiB`** (`+6.0 MiB`, **`3.24×` less than Selkies**) |
| Input | `click_at_xy` IPC 5 s timeouts → JS `.click()` fallback | 100% real X11 (`#57`, `#48`, `#61`) | 100% real X11 + auto-wait + effect diff |
| Security guards | None | Anti-SSRF blocked `169.254.169.254` + audit redacted `"15 chars"` | Anti-SSRF + `doghot.try()` + `GET /audit` `200` with Bearer token |

Date: `2026-12-20`. Extracted value matched on all three runs: `Southern Copper Corporation` (`SCCO` at `https://perdata.site/empresa/SCCO`), `US$ 141.44` (`-0.04%`, SMV close `2026-12-18`).

## Additional Local v0.4 Measurements
- Saved recipe (`perdata_ticker` via `doghot.recipes.save` + `doghot.recipes.run`): **`3.59 s` end-to-end in 1 single call** (`0` manual `wait()`, real X11, full-page Markdown `read()`).
- Remaining DX observation from Hermes: the canonical example in `catalog.rs` used `{ role: "textbox" }`, which matched PerData's newsletter email input (`tu@correo.com`) before the search `combobox`. Switching to `{ role: "combobox" }` worked immediately.
