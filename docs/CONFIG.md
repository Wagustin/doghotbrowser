# Configuration

`doghot serve --config path/to/doghot.toml` loads settings from TOML. If the
file does not exist, the built-in defaults are used; other file errors fail
startup. Environment variables override TOML, and TOML overrides defaults.
Unknown TOML keys are ignored.

In the container the TOML file is `/data/doghot.toml`. After changing `.env`, recreate the container: `docker restart` keeps the old values.

```toml
http_addr = "0.0.0.0:7300"
profile_dir = "/data/profile"
state_dir = "/data/state"
agent_token = "replace-me-with-32-plus-characters"
human_token = "replace-me-with-a-different-token"
window_size = "1280x800"

[rest]
light_after = "5m"
deep_after = "45m"
```

Compatibility aliases: `DOGHOT_PROFILE` (`profile_dir`, TOML key `profile`),
`DOGHOT_LISTEN` (`http_addr`, TOML key `listen`), `DOGHOT_AGENT_TOKEN`
(`agent_token`) and `DOGHOT_HUMAN_TOKEN` (`human_token`). The canonical name
wins when both are set. Boolean variables accept `1|true|yes|on` and
`0|false|no|off`; anything else fails startup.

## Tokens and bind address

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_TOKEN_AGENT` | `agent_token` | empty | Bearer token for agent requests: `/mcp`, `/catalog`, `/query`, `/execute`, and read access to `/audit` |
| `DOGHOT_TOKEN_HUMAN` | `human_token` | empty | Bearer token for human endpoints: `/vnc`, `/watch`, `/control`, `/release`, `/approve`, `/deny`, `/approvals`, `/reset`, `/audit` |
| `DOGHOT_HTTP_ADDR` | `http_addr` | `0.0.0.0:7300` | HTTP bind address |
| `DOGHOT_INSECURE_DEV` | — | unset | `1` skips token validation at startup; only honoured when bound to `127.0.0.1` |

Unless `DOGHOT_INSECURE_DEV=1` is combined with a `127.0.0.1` bind, startup
fails unless both tokens are set, at least 32 characters each and distinct
from each other. Empty tokens never authenticate: with no tokens every
protected endpoint answers `401`, so `DOGHOT_INSECURE_DEV` is for local
development only and leaves the API locked until real tokens are set.

## Paths and display

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_PROFILE_DIR` | `profile_dir` | `/data/profile` | Persistent Chromium profile |
| `DOGHOT_STATE_DIR` | `state_dir` | `/data/state` | Runtime state directory |
| `DOGHOT_CHROMIUM` | `chromium` | `/usr/lib/chromium/chromium` when present, else `chromium` from `PATH` | Chromium binary |
| `DOGHOT_DISPLAY` | `display` | `:0` | X display for Xvnc and Chromium |
| `DOGHOT_RFB_SOCKET` | `socket` | `/run/doghot/rfb.sock` (the image sets `/data/state/rfb.sock`) | VNC unix socket |
| `DOGHOT_WEB_DIR` | — | `/app/web`, then `web` | First root searched for viewer static assets |
| `DOGHOT_WINDOW_SIZE` | `window_size` (or `width`/`height`) | `1280x800` | X/Chromium dimensions, `WIDTHxHEIGHT` |
| `DOGHOT_UPLOAD_DIR` | — | `<state_dir>/uploads` | Root for files accepted by the `upload` tool; relative paths are resolved inside it, and paths or symlinks leading outside it are rejected. Created at startup |
| `DOGHOT_DOWNLOAD_DIR` | — | `<state_dir>/downloads` | Directory Chromium downloads land in; listed by the `downloads` tool. Created at startup |

## Chromium behaviour

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_LOW_MEMORY` | `browser.low_memory` | `true` | Trims background services and caps heap, cache and renderer count; disables notifications and autoplay |
| `DOGHOT_DISABLE_GPU` | `browser.disable_gpu` | `false` | Set `true` where WebGL is not needed |
| `DOGHOT_ULTRA_COMPACT` | `browser.ultra_compact` | `false` | Fewer processes: enables `NetworkServiceInProcess2` and `--in-process-gpu` and caps old space at 128 MB. Site isolation stays on |
| `DOGHOT_MEMORY_MERGE` | `browser.memory_merge` | `false` | Linux `PR_SET_MEMORY_MERGE` opt-in per Chromium process, best-effort |
| `DOGHOT_CHROMIUM_ARGS` | `browser.extra_args` | none | Extra space-separated flags; `--no-sandbox`, `--enable-automation*`, `--remote-debugging-port*`, `--headless*` and `--disable-blink-features=AutomationControlled` are dropped |
| `DOGHOT_MAX_OLD_SPACE_MB` | `browser.max_old_space_mb` | `256` | V8 old-space cap in MB; applied only under low memory |
| `DOGHOT_DISK_CACHE_MB` | `browser.disk_cache_mb` | `32` | Chromium disk cache size in MB; applied only under low memory |
| `DOGHOT_RENDERER_LIMIT` | `browser.renderer_process_limit` | `2` | Renderer process cap; applied only under low memory |
| `DOGHOT_EPHEMERAL` | — | unset | `1|true|yes` deletes `profile_dir/Default` at startup |
| `DOGHOT_DRIVER` | — | `cdp` | `cdp` (DevTools protocol), `computer` (experimental, see below) or `extension` (in development, do not use); any other value stops startup |

### Computer driver (experimental, incomplete)

`DOGHOT_DRIVER=computer` starts Chromium without any remote debugging flag. It
reads the page through the accessibility tree (AT-SPI) and acts with the X11
mouse and keyboard. Use it only to try it out, in a separate container.

- Works: `navigate`, `read`, `view`, `find`, `findAll`, `url`, `title`, and
  mouse and keyboard actions, plus `tabs`, `dialog`, `downloads` and
  hibernation.
- Popups and other windows are tabs like the rest: list, activate and close
  them with `tabs`. Every action raises the window of the active tab first and
  is refused if another window covers the point. When a popup closes, the tab
  that was active before it is used again.
- Chromium only describes the selected tab of each window. The others are
  listed with the address and title last seen, empty if they never were. The
  same goes for a window behind another one whose page moved meanwhile.
- The address bar of a popup is read-only, so `navigate` and `reset` in a popup
  open a normal tab in its place and close it.
- Chromium runs without GPU, whatever `DOGHOT_DISABLE_GPU` says, so there is no
  WebGL.
- If the accessibility bus drops the connection it is opened again. If the bus
  itself ended, Chromium is closed and started again with the same pages.
- JavaScript dialogs are reported and wait for `dialog`. Nothing accepts them
  on its own; they are only dismissed when their page is closed for having a
  blocked address or by `reset`, which also agree to leave the page. Accepting a prompt without a text keeps the
  text it came with. `navigate` answers an error while a dialog is open or
  when one opens during it: answer the dialog, then navigate again.
- Dialogs are recognised by their English titles. The Chromium
  of the image has no translations, so they stay in English with `--lang=es`
  too; a Chromium of your own that has them must run in English.
- Downloads go to `DOGHOT_DOWNLOAD_DIR` through the profile's preferences,
  updated before each start. Opening the address of a download directly
  answers a timeout, because the page does not change. Files Chromium holds
  for confirmation stay with a temporary name.
- `upload` takes the same files as with `cdp` (inside `DOGHOT_UPLOAD_DIR`, links
  resolved). It clicks the target, with the approvals of any click, and types
  the path in the native file chooser, where it is read back before accepting.
  The file is first linked or copied, alone, into a new directory of
  `<state_dir>/attached`, which is emptied when Chromium starts.
  The target must be the visible button, label or input that opens the chooser;
  `file:N` only counts visible inputs without a file yet. On any problem the chooser is closed and
  an error returned. Choosers of folders are not supported.
- When a click opens the file chooser, every action answers that it is open
  until `upload` or `dialog(false)`. The agent can neither type nor click in it.
- The image only allows native file choosers with this driver. They can show
  every file the container can read, `/data` included, so any chooser is closed
  while a person has the control in the viewer, who therefore cannot attach
  files. One may still be visible for a moment.
- Screenshots (`view` with mode `screenshot`) are a JPEG of the visible page
  without the toolbar, with frames of a blocked address painted black. As with
  `cdp`, they show whatever the page shows: password fields as dots, but also a
  secret that the page itself reveals. Refused while a dialog is open.
- Secrets are only typed into an enabled field of the page itself, never of a
  frame, that has the focus, while the address bar shows the host of the page.
  Sites with accented or other non-ASCII domains are refused. A password stops
  half way if its field or its window loses the focus.
- Approvals look at everything under the point to click, covered or not, so
  they may ask more often than with `cdp`. When the page or its address cannot
  be read, or a dialog is open, the action is refused instead. The click that
  `secrets.fill` makes on its target counts as a click.
- Points outside the visible page are refused, also for elements scrolled out of
  it. Text, Enter, Space and Ctrl or Alt keys are refused while the address bar
  has the keyboard.
- The address block covers the page and every frame in it, checked before and
  after each read. Text in frames with a blocked address is left out.
- Reads at most 2,000 nodes per page and says so when it cuts. Password fields
  never report a value.
- Links have no `href`, scroll positions are always 0, elements covered by
  others are still listed, and the end of loading is estimated.
- Chromium closes by closing its windows, popups first, also to hibernate; the
  popups are not opened again. If that does not
  work, for example because a dialog is open, it gets SIGTERM. `DOGHOT_MEMORY_MERGE` has no effect.

## Rest

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_REST_LIGHT_AFTER` | `rest.light_after` | `5m` | Idle time before light rest |
| `DOGHOT_REST_DEEP_AFTER` | `rest.deep_after` | `45m` | Idle time before deep rest |
| `DOGHOT_REST_PROPOSAL_TTL` | `rest.proposal_ttl` | `60m` | How long a rest proposal stays open |
| `DOGHOT_REST_DEEP_MODE` | `rest.deep_mode` | `hibernate` | `hibernate` stops Chromium (SIGTERM) and Xvnc, and starts both again on wake; `pause` suspends Chromium (SIGSTOP) and keeps Xvnc running |

Further `[rest]` options exist only in TOML: `propose_after_tab_idle`
(`30m`), `default_action` (`discard`), `heavy_bg_mb` (`300`), `heavy_bg_for`
(`10m`), `kill_tab_mb` (`700`) and `keep_origins`.

## Human input

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_HUMAN_PACE` | `human.pace` | `fast` | `fast` or `human` typing/mouse pacing; unknown values fall back to `fast` |

## Code Mode

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_MODE` | — | `code-js` | `code-js` (embedded Boa JavaScript engine) or `classic` (one tool per turn); unknown values fall back to the build default |
| `DOGHOT_MAX_SCRIPT_CALLS` | — | `32` | Tool calls allowed per script, 1–100 |
| `DOGHOT_SCRIPT_TIMEOUT_SECS` | — | `60` | Wall-clock timeout per script, 1–300 |
| `DOGHOT_MAX_OUTPUT_BYTES` | — | `262144` | Script output cap in bytes, 4096–1048576 |
| `DOGHOT_WORKER_CPU_SECS` | — | `60` | CPU-seconds rlimit for the isolated JS worker; doghotd sets it to the script timeout plus one second when it spawns the worker |

Values outside the stated range fall back to the default.

## Navigation guard

Non-web schemes and literal private or metadata IP addresses are blocked by
default. Host names are resolved and blocked when they point to such an address.

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_ALLOW_LOCAL` | — | unset | `1|true|yes|on` turns off the private, loopback and metadata address block (`file:` stays blocked by the image's browser policy) |
| `DOGHOT_ALLOWED_HOSTS` | — | empty | CSV of extra `Host` names accepted on requests without a token (`127.0.0.1`, `localhost` and `[::1]` always are) |
| `DOGHOT_ALLOW_PRIVATE_HOSTS` | — | empty | CSV of host names that may resolve to private addresses; other names that do are blocked |
| `DOGHOT_ALLOW_DOMAINS` | — | empty | CSV host allowlist; when set, only these hosts may be navigated to |
| `DOGHOT_BLOCK_DOMAINS` | — | empty | CSV host blocklist |

## Approvals

The approval gate is off unless `DOGHOT_GUARD_ACTIONS` or
`DOGHOT_GUARD_DOMAINS` is set. Pending approvals appear in the viewer and
expire after the TTL. Hermes vault items of kind `payment` always request
approval on fill regardless of these settings.

Both ends of a drag, the message of a `confirm`, `prompt` or leave-page dialog
before it is accepted, the labels under a click and Enter in a field of several
lines are checked too. An Alt access key that would press a guarded element is
refused: click the element instead. A dialog that needs approval cannot be
answered from the link: it is refused, and a person answers it in the viewer.

With `DOGHOT_VIEWER_URL` and `DOGHOT_VIEWER_PIN` set, a `click` or `drag` that needs approval does not
wait, on the `cdp` driver: it returns `approval_needed` and presses nothing.
The agent calls `doghot.handoff` and sends the link; the viewer shows what would
be pressed, the address and a picture of the page, with Approve and Reject.
Once a person approves, the agent repeats the same action. The approval lasts 10
minutes from the question, works once, is lost if the agent types, moves the mouse,
scrolls, navigates or clicks anything else in between, and is for that tab, that load of the page and its full
address, that button, click count, element, point and what is under it, and the
same for where a drag ends; anything else is a new question.

The same goes for keys, typed text and secret fills that need approval. A key or
a line break is tied to the focused element, what it holds and what it would
press. Text stops right before the key that needs approval and says what is left
to type, so nothing is typed twice. One approval covers the click and the fill
of one credential in one field; the person sees its id and the site, never the
value. Clicks and keys inside a frame of another site, and other drivers, still
wait.

It cannot tell apart a list that reuses its elements for other rows, or see an
amount that changes next to an unchanged button: a total is not checked.
Line breaks inside a text of several lines do not press Enter where that would
need approval; a break at the end does.

With approvals on, the mouse moves to the target first and what is under it
is read again right before pressing; Enter, Space and typed line breaks read
the focused element, and the buttons of its form, in the same way. With
`DOGHOT_GUARD_ACTIONS`, an action is refused when that cannot be read, e.g.
inside a frame from another site. Filling a secret clicks its field, so that
click may need approval too. A page can still change its labels during the
press itself or lie in them: list the sites that matter in
`DOGHOT_GUARD_DOMAINS`.

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_GUARD_ACTIONS` | — | empty | CSV of action names matched case-insensitively against the names of what a click, Enter or Space would press |
| `DOGHOT_GUARD_DOMAINS` | — | empty | CSV of domains where every click and Enter submit needs approval |
| `DOGHOT_APPROVAL_TTL_SECS` | — | `45` | Pending-approval lifetime in seconds, 1–300; capped at `DOGHOT_SCRIPT_TIMEOUT_SECS` minus 10 s, at least 5 s |

## Vault

On resolve, the first configured provider that has the credential wins:
file, then command, then Hermes. The file provider reads JSON of the form
`{"credentials": [...]}`; it decrypts age-encrypted files when the path ends
in `.age` or `DOGHOT_VAULT_AGE_KEY` is set (an age identity file, passed to
the `age` CLI).

| Environment variable | TOML key | Default | Description |
| --- | --- | --- | --- |
| `DOGHOT_VAULT_FILE` | `vault.file` | none | Path to the JSON vault file |
| `DOGHOT_VAULT_AGE_KEY` | `vault.age_key` | none | Age identity file for encrypted vaults |
| `DOGHOT_VAULT_CMD` | `vault.command` | none | Shell command for an external vault (such as `op`, `bw` or `pass`) |
| `DOGHOT_VAULT_HERMES_DIR` | `vault.hermes_dir` | none | Hermes Fernet vault directory (`vault.key`, `vault.json.enc`); mount read-only |
| `DOGHOT_VAULT_HERMES_ITEMS` | — | empty | CSV allowlist of Hermes item ids; `*` allows every item. Origin binding still applies |

## Set by doghotd

These names are not read from the environment by doghotd itself. doghotd sets
them for the command vault provider's child process (`sh -c "$DOGHOT_VAULT_CMD"`):

| Variable | Value |
| --- | --- |
| `DOGHOT_VAULT_OP` | `list` or `get` |
| `DOGHOT_CREDENTIAL_ID` | id of the credential being resolved (only for `get`) |
| `DOGHOT_CREDENTIAL_FIELD` | `username`, `password` or `totp` (only for `get`) |

## Remote help viewer (experimental)

When the agent hits a CAPTCHA, a verification code or a payment, a person can take over the browser from a phone. The agent calls `doghot.handoff(reason)` and gets a link and a code to send in the chat.

### What you need

| For | You need |
|---|---|
| The browser itself | Docker on Linux x86_64 or ARM64; Docker Desktop is untested ([platforms](../README.md#requirements)). No Cloudflare. |
| Trying remote help | [`cloudflared`](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/) on the host. No account; the address is random and changes on every start. |
| A fixed address | A Cloudflare account, a domain managed by Cloudflare, `cloudflared`, and its tunnel credentials. |

Any other proxy or tunnel that terminates TLS and keeps the `Host` header also works.

### Variables

The listener is off unless `DOGHOT_VIEWER_ADDR` is set.

| Variable | Default | Meaning |
|---|---|---|
| `DOGHOT_VIEWER_ADDR` | — | Listen address of the viewer only listener, for example `0.0.0.0:7310`; publish it as `127.0.0.1:7310` |
| `DOGHOT_VIEWER_URL` | — | Origin people open, for example `https://help.example.com`; no path. Required with `DOGHOT_VIEWER_ADDR` |
| `DOGHOT_VIEWER_PIN` | — | At least 8 characters, chosen by the owner and asked to sign in with the code. Without it the agent, which has the link and the code, could sign in and approve itself, so approvals wait as they do without a viewer. It does not protect from an agent that can read the file it is set in or use Docker. Five wrong ones lock sign in for an hour |

### How the door works

Tapping the screen takes control and opens the phone keyboard.

It is closed until the agent asks. Each request makes a new code that works once, for 15 minutes; the session it opens lasts at most 30. It closes when the person presses Done, after five wrong codes, when the agent asks again (unless an approval is waiting), or on restart. This listener serves the viewer only: no `/mcp`, no script routes, no tokens. The agent's own browser is refused the published address.

The link and the code travel in the same chat. Whoever reads that chat before you, while the code is unused, can get in.

### Security key

A passkey (WebAuthn) can take the place of the code. It needs `DOGHOT_VIEWER_PIN` and a
lasting name in `DOGHOT_VIEWER_URL`: not an IP address and not a `trycloudflare.com` tunnel.

1. Ask the agent for help, open the link on your phone, sign in with code and PIN.
2. Press **Create a security key** and confirm with your face or finger. Check the address
   bar first: the key is made for that host only.
3. From then on open the link and press **Unlock with your security key**. A signed in key is
   enough to approve. The code alone no longer opens anything.

**Another device** (a Mac, a Windows PC, a second phone): ask the agent for help, open the
link there, press **This device has no key**, enter code and PIN, and create its key. Up to
10. Phones also sync a key through their account (iCloud, Google), and a computer can use a
phone through the browser's QR code. The PIN stays a way in together with a fresh code, so
make it long and keep it in a password manager, and check the address bar before typing it.
If you remove `DOGHOT_VIEWER_PIN`, only the keys open the door and `handoff` sends no code.
In-app browsers of some chat apps cannot use keys: open the link in Safari or Chrome.

**Lost a device:** delete `/data/state/passkey.json`
(`docker compose exec <service> rm /data/state/passkey.json`) and ask for help again. Every key is
forgotten: add your devices again with code and PIN. It takes effect at once, but sessions already open last up to 30
minutes unless the container is restarted. A file that cannot be read keeps everybody out
until it is deleted. Changing the host of `DOGHOT_VIEWER_URL` also leaves the key unused.

Whoever can use Docker on the host, or write to the data volume, can replace the key.

### Quick try, no account

1. Start the tunnel and leave it running. It prints an `https://….trycloudflare.com` address:

```sh
cloudflared tunnel --url http://127.0.0.1:7310
```

2. In another shell, at the repository root, add the address to `.env`. On later runs, edit these lines instead of adding them again:

```sh
printf 'DOGHOT_VIEWER_ADDR=0.0.0.0:7310\nDOGHOT_VIEWER_URL=%s\n' 'https://YOUR-NAME.trycloudflare.com' >> .env
```

3. Recreate the container; `docker restart` does not reread `.env`. The sessions stay in the `doghot-data` volume. Run `docker stop doghot && docker rm doghot`, then the `docker run` command from [AGENTS.md](../AGENTS.md#run) with `-p 127.0.0.1:7310:7310` added. With Compose, uncomment the 7310 port and run `docker compose up -d`.

4. Check that `docker logs doghot` shows `remote help viewer listening`.

The address changes each time cloudflared starts: repeat steps 2 and 3.

### Fixed address

With a locally managed tunnel:

```sh
cloudflared tunnel login                 # saves ~/.cloudflared/cert.pem
cloudflared tunnel create doghot         # saves ~/.cloudflared/<id>.json
cloudflared tunnel route dns doghot help.example.com
```

```yaml
# ~/.cloudflared/config.yml
tunnel: doghot
credentials-file: /home/you/.cloudflared/<id>.json
ingress:
  - hostname: help.example.com
    service: http://127.0.0.1:7310
  - service: http_status:404
```

Start the tunnel and keep it running:

```sh
cloudflared tunnel run doghot
```

With a tunnel managed in the Cloudflare dashboard instead, add the public hostname there and run `cloudflared tunnel run` with the tunnel token in the `TUNNEL_TOKEN` environment variable.

`cert.pem`, the tunnel credentials file and the tunnel token give control of your tunnel. Never commit them or paste them into a chat. Publish only the viewer port, never the main one.
