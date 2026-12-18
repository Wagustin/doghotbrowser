# Rest companion extension

Load this MV3 extension as an unpacked extension in the managed Chromium profile.
It uses Chrome native messaging, not an HTTP endpoint. Register
`com.doghot.rest` as a native-messaging host in Chromium's
`NativeMessagingHosts` directory; its manifest must set `path` to the absolute
path of `native_host.py`, `type` to `stdio`, and `allowed_origins` to this
extension's `chrome-extension://<id>/` origin. Install the script executable
and set `DOGHOT_REST_SOCKET` to the daemon's Unix socket (default
`/run/doghot/rest.sock`). The daemon must consume one JSON object per line.

The extension reports pinned/audible tabs, dirty forms and active downloads.
It also exposes a `discard` runtime message for the daemon bridge. Form
contents are never read or sent.
