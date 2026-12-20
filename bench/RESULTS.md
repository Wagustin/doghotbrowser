# doghotbrowser — Benchmark Results (Hermes on `wagus-server`)

Task: open `https://perdata.site`, dismiss cookie banner, search `"Southern Copper"`, open `SCCO.LM`, extract company/ticker, price, daily variation, annual range, and final URL. Model: `muse-ember-1.1` (same task & prompt structure).

| Metric | Selkies (`agustin-agent-desktop`) | `doghotbrowser` v0.3 Code Mode |
|---|---:|---:|
| Status | `rc=1` (`max_iterations_reached(15/15)`) | `rc=0` (`completed=true`) |
| Wall-clock | `124.02 s` | `67.37 s` (`-45.7%`) |
| API calls | `15` | `9` (`-40.0%`) |
| Total tokens | `498,852` (in `495,399` / out `3,453`) | `314,015` (in `308,552` / out `5,463`) (`-37.1%`) |
| Container RAM | `274.6 → 535.9 MiB` (`+261.3 MiB`) | `178.1 → 208.6 MiB` (`+30.5 MiB`, `2.57×` less) |
| Input | `click_at_xy` IPC 5 s timeouts → JS `.click()` fallback | 100% real X11 (`#57`, `#48`, `#61`) |
| Security guards | None | Anti-SSRF blocked `169.254.169.254` + audit redacted `"15 chars"` |

Date: `2026-12-20`. Extracted value matched on both runs: `Southern Copper Corporation` (`SCCO` at `https://perdata.site/empresa/SCCO`), `US$ 141.44` (`-0.04%`, SMV close `2026-12-18`).
