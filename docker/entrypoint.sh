#!/bin/sh
set -eu

mkdir -p "$DOGHOT_PROFILE_DIR" "$DOGHOT_STATE_DIR"
chmod 0700 "$DOGHOT_PROFILE_DIR"
if ! pgrep -x Xvnc >/dev/null 2>&1; then
  rm -f /tmp/.X0-lock /tmp/.X11-unix/X0
fi
rm -f "$DOGHOT_PROFILE_DIR/SingletonLock" \
  "$DOGHOT_PROFILE_DIR/SingletonSocket" "$DOGHOT_PROFILE_DIR/SingletonCookie"
exec /usr/local/bin/doghot serve --config "${DOGHOT_CONFIG:-/data/doghot.toml}"
