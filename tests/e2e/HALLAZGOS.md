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
