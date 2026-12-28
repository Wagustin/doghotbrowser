# Changelog

## 1.5.1 — 2026-12-28

### Fixed
- Heavy sites no longer crash their tab: `DOGHOT_ULTRA_COMPACT` stopped
  capping the JavaScript heap at 128 MB, and the default cap is now 512 MB.
- A file or request lost while the remote page loads (a phone changing
  network) no longer leaves it looking like the local panel, not signed in:
  the page loads again by itself.
- Errors for a stuck page and for a write inside `query` say what to do.

## 1.5.0 — 2026-12-28

### Added
- Tabs stay open with their pages and forms (`cdp` driver), up to
  `DOGHOT_MAX_TABS` (6). Past it, opening fails and nothing is closed.
- `doghot.tabs.activate` and `close` take a `targetId`.
- Google's own sign-in button frame can be clicked with the approval gate on.
  Every other frame of another site is still refused.

### Changed
- `secrets.fill` and `fill("#id")` scroll to the field first.
- A refused fill or click says why: off the screen, inside a frame, wrong field.
- A hidden secret reads `[stored secret hidden by doghot]`, not `[redacted]`.

### Fixed
- After hibernation, or after the person changed tabs, the agent works on its
  own tab again.

## 1.4.0 — 2026-12-27

### Changed
- Without a PIN, opening the handoff link signs in: there is no button to tap.
- Approving or rejecting closes the session, unless the person is watching.
- The remote page is in Spanish on a phone set to Spanish.
- `doghot.handoff` returns the `url` only; the separate `code` field is gone.

## 1.3.0 — 2026-12-27

### Added
- The handoff `url` carries the one time code: one tap signs in, with nothing to copy.
- `doghot.handoff(reason, {watch: true})`: the person looks while the agent keeps working, and can take control.
- `DOGHOT_VIEWER_APPROVE_WITHOUT_PIN=1`: Approve and Reject without a PIN, by the owner's choice. The agent could then approve itself.

## 1.2.1 — 2026-12-26

### Fixed
- With approvals on, typing in a search box could ask for approval: guard words were matched against the text of the whole area around it.
- Enter in a form that has a submit button no longer counts its plain buttons, such as the one that clears a search box.

### Known limits
- A form with a harmless submit button and a guarded plain button that a script presses on Enter is not asked about.

## 1.2.0 — 2026-12-26

### Added
- Approve from your phone (experimental): with `DOGHOT_VIEWER_URL` and `DOGHOT_VIEWER_PIN`, a guarded click, drag, key, typed line or secret fill does not wait. The viewer behind the link shows what would be done, where and a picture; the approval works once, for 10 minutes, and is dropped if the agent does anything else, the page reloads or the button changes. Other text, such as a total, is not checked.
- Experimental `DOGHOT_DRIVER=extension`, in development: it installs, types addresses and handles tabs, and does not read pages yet.

### Security
- Several ways around the approval gate are closed: the end of a drag, accepting a dialog, Enter in message boxes, Alt access keys, the label of a button, a button called something other than what it says, a space after the focus jumps on its own, and moving the mouse between the question and the action.
- With approvals on, line breaks inside a text of several lines no longer press Enter where that would need approval; the last one still does.
- Accented guard words match in capitals too, and URLs with a disguised host are refused.
- Five wrong codes no longer end the session of the person already in the viewer.

### Fixed
- Screenshots timed out with `DOGHOT_ULTRA_COMPACT=1` and the GPU on.
- A page stuck in a loop made every `navigate` take a minute; it now gives up much sooner.

### Known limits
- Picking an option of a list with the arrows and Enter, and access keys that are not ASCII, are not checked.
- With approvals on, Enter in a field asks when any button of its form, or of the page if it has no form, matches a guarded word, even if that is not what sends. Words match inside other words: `pay` matches `PayPal`.

## 1.1.1 — 2026-12-25

### Security
- `DOGHOT_GUARD_ACTIONS`: a button that changed its name after the page was read, or when the mouse reached it, was clicked without approval. The `cdp` driver trusted the name of the last read. Both drivers now move the mouse, read what is under it and only then press, and refuse when it cannot be read.
- Enter, Space and typed line breaks now check the focused element and the buttons of its form, also after a tab inside the typed text.

### Changed
- With approvals on, both drivers refuse clicks and activating keys while a JavaScript dialog is open, and clicks inside frames from another site are refused by `cdp` when `DOGHOT_GUARD_ACTIONS` is set.

## 1.1.0 — 2026-12-25

### Added
- Experimental `DOGHOT_DRIVER=computer`: Chromium starts without any debugging flag, so `navigator.webdriver` is false. Pages are read through the accessibility tree and driven with the X11 mouse and keyboard. The default driver is still `cdp` and works as before.

### Limits of the computer driver
- Approvals are weaker than with `cdp`: the accessibility tree can lag the page for an instant.
- No WebGL, and large pages use more memory.
- Tested on local test pages only, not on real accounts.

## 1.0.4 — 2026-12-24

### Changed
- Internal: everything that speaks CDP now sits behind a driver interface. No change in behaviour.

## 1.0.3 — 2026-12-24

### Changed
- Pages get the notification and speech APIs like in any browser; notification prompts are denied by policy.

### Removed
- Unused noVNC pages, old benchmark scripts and three CDP methods nothing called.

## 1.0.2 — 2026-12-24

### Fixed
- Hibernation quits Chromium cleanly, so cookies set just before sleeping are kept.
- The tab in use is no longer closed for memory, and memory is no longer counted once per tab.

### Added
- ARM64 image for 1.0.1 (`v1.0.1-arm64`, `v1.0.1-multiarch`), built from the release tag and tested on an ARM runner. The amd64 image is unchanged.
- Instructions for ARM64, macOS and Windows. Docker Desktop is documented but not tested.

## 1.0.1 — 2026-12-23

First release of the 1.x series. The `v1.0.0` tag was never released: a test failed and nothing was published.

### Added
- Experimental remote help viewer: `doghot.handoff(reason)` opens a viewer only listener with a code that works once, closed again when the person presses Done. Includes a typing box for phones.
- Stability promise for 1.x.

### Removed
- An unused browser test with outdated labels.

## 0.9.1 — 2026-12-23

### Fixed
- Startup, wake and restart no longer fail when restored tabs are not there yet.
- An unanswered approval is reported before the script times out.
- A login popup that closes itself no longer leaves the agent on a dead tab; closing the last tab is refused.
- A timed out script releases held keys and buttons and names the call it was in.
- `upload` works with hidden file inputs (`file:0`, or the only input of the page).
- Dialogs in new tabs and popups are reported.

### Security
- Address bar, new tab, close and developer tools shortcuts are refused, as are clicks above the page.

### Changed
- The published image is the one the release tests ran against.
- The default approval TTL is 45 s and stays below the script timeout.

## 0.9.0 — 2026-12-22

Lighter and cheaper to drive.

- `DOGHOT_ULTRA_COMPACT` keeps site isolation and no longer forces one renderer (measured after 15 real pages: about 160 MiB instead of 310).
- The rest loop samples process memory only on level changes and every 15 s.
- `doghot-run` prints compact output; `searchTools` with a query omits the long hints.
- Accented and non-Latin characters are no longer lost when typing fast.
- `navigate` fails on network errors and adds a `hint` on nearly empty pages; the first read after waking is not empty.
- Errors name unknown methods and suggest the close one; `scroll` honours `at`.
- Host names that resolve to private addresses are blocked (`DOGHOT_ALLOW_PRIVATE_HOSTS` lists exceptions).

## 0.8.0 — 2026-12-22

Security release, from an audit of 0.7.0. Upgrade.

- Policy closes the browser's own UI to the agent (`file:`, `javascript:`, `chrome:`, DevTools): it could read local files, including a filled password. Chromium no longer offers to save passwords.
- Filled passwords are redacted from every tool result.
- Space, modifier combinations, typed spaces and drag now go through the approval gate.
- A page that moves itself to a blocked address is closed before its content is returned.
- The viewer copies the remote clipboard only when asked.
- Requests without a token must use a local `Host` name (`DOGHOT_ALLOWED_HOSTS` adds more).
- The script worker no longer inherits tokens; examples drop all capabilities and set `no-new-privileges`.

## 0.7.0 — 2026-12-22

- An approved click is checked again against the page before it is sent; an approval that times out or is abandoned no longer stays listed.
- Shutdown resumes a paused Chromium before asking it to quit.
- End-to-end tests cover approvals and persistence of cookies and storage across a restart and a hibernation.
- A release is published only after CI, end-to-end and image tests pass on the tagged commit.
- New [SECURITY.md](SECURITY.md).

## 0.6.1 — 2026-12-22

- Xvnc no longer opens a TCP port; the viewer reaches it only through the Unix socket.
- Code Mode serves only the tools it lists (`searchTools`, `query`, `execute`), plus `view` for screenshots. `DOGHOT_MODE=classic` serves one tool per action.
- Script errors report the caller's line numbers and add a hint for unknown methods and `await`.
- The web viewer and `scripts/doghot-guardar` are in English (`--permisos` still works; `--permissions` added).
- New [AGENTS.md](AGENTS.md): install and client setup guide for AI agents. Example tokens in the README are now generated.

## 0.6.0 — 2026-12-22

- New tools: `dialog` answers JavaScript dialogs (alert, confirm, prompt, beforeunload); while one is open, `view`, `navigate` and `upload` report it instead of hanging. `upload` attaches a file from the upload dir to an `input[type=file]`; `downloads` lists the download dir.
- Uploads and downloads default to `uploads` and `downloads` under the state dir (`/data/state` in the image), created at startup.
- Actions are serialized, including Code Mode primitives; a tab closed by the page is replaced by another open tab; every CDP call times out after 30 s.
- Navigation guard reads short, octal, hex and decimal IPv4 forms, IPv4-mapped IPv6 and carrier-grade NAT addresses.
- Navigation returns earlier on small pages that stop changing; empty renders still wait.
- Shutdown asks Chromium to quit (`Browser.close`) before falling back to SIGTERM.
- The unused `extension/` directory was removed.

## 0.5.3 — 2026-12-21

- The view now includes same-process frames; coordinate clicks are labelled with the accessible name.
- Activating a popup no longer closes the tab that opened it.
- Enter approval covers Return, keypad Enter and typed newlines.
- Credential fill refuses targets inside frames.
- New end-to-end phases (vault, popup, frames) run by default.

## 0.5.2 — 2026-12-21

- `DOGHOT_VAULT_HERMES_ITEMS=*` allows every item in a Hermes vault.
- New `scripts/doghot-guardar`: store a login in the Hermes vault from stdin.

## 0.5.1 — 2026-12-21

- Secrets fill fixed: the named target is clicked and verified under the pointer before any key is sent.
- Credential error messages stay scrubbed in fill results.
- Coordinate hit testing fixed; Chromium flushes on SIGTERM.

## 0.5.0 — 2026-12-21

Covers all work since v0.1.0; the 0.2–0.4.3 iterations were not tagged separately.

Security:

- Origin-locked secrets vault (`secrets` tool) with TOTP and password masking; fill boundaries hardened and credential errors scrubbed.
- Tokens are required: agent and human tokens must be distinct and at least 32 characters; admin endpoints check request origins.
- Approval gate for guarded actions and domains, visible to the human only.
- JavaScript execution isolated in a worker process with CPU and memory rlimits.
- Navigation guard fixes: approval domain parsing, coordinate approval labels.
- Secret scanning in CI.

Code Mode:

- JavaScript Code Mode on an embedded Boa engine (`searchTools`, `query`, `execute`) alongside the classic tools.
- Recipes (`doghot.recipes.save`/`run`), semantic locators, auto-wait, action effects and `read()` as Markdown.
- Offscreen scrolling for clicks outside the viewport.

Browser, view and runtime:

- View upgrades: article read, grouped multi-tables, vignette recovery, multi-pass popup dismissal, page-scope find, auto-hydration.
- Hibernation is blocked while requests are active; RAM budgets enforced across rest phases.
- Custom seccomp profile validated by the CI image test matrix.
- Native Hermes Fernet vault reader.
- `doghot-run` CLI for the Code Mode HTTP endpoints.

Docs and identity:

- README and SVGs rewritten in a plain editorial style with corrected claims; new mark and benchmark results.