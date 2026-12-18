#!/bin/sh
set -eu

mkdir -p "$DOGHOT_PROFILE_DIR" "$DOGHOT_STATE_DIR"
chmod 0700 "$DOGHOT_PROFILE_DIR"
exec /usr/local/bin/doghot "$@"
