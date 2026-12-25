#!/bin/sh
set -eu

mkdir -p "$DOGHOT_PROFILE_DIR" "$DOGHOT_STATE_DIR"
chmod 0700 "$DOGHOT_PROFILE_DIR"

xvnc_running=0
for comm in /proc/[0-9]*/comm; do
  if [ -r "$comm" ] && [ "$(cat "$comm" 2>/dev/null || true)" = "Xvnc" ]; then
    xvnc_running=1
    break
  fi
done
if [ "$xvnc_running" -eq 0 ]; then
  rm -f /tmp/.X0-lock /tmp/.X11-unix/X0
fi
rm -f "$DOGHOT_PROFILE_DIR/SingletonLock" \
  "$DOGHOT_PROFILE_DIR/SingletonSocket" "$DOGHOT_PROFILE_DIR/SingletonCookie"
# Only the computer driver attaches files through the native file chooser, and
# only the extension driver installs the extension.
policy=/tmp/doghot-driver-policy.json
rm -f "$policy"
case "${DOGHOT_DRIVER:-}" in
  computer) ln -s /etc/chromium/computer-policy.json "$policy" ;;
  extension) ln -s /etc/chromium/extension-policy.json "$policy" ;;
  *) echo '{}' > "$policy" ;;
esac
exec /usr/local/bin/doghot serve --config "${DOGHOT_CONFIG:-/data/doghot.toml}"
