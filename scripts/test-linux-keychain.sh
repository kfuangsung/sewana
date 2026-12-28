#!/usr/bin/env bash
# Test the app's keychain code against a throwaway GNOME keyring: its own D-Bus session and
# its own home folder, so your real keyring is never touched.
#
#   sudo apt install gnome-keyring dbus     # usually there already
#   scripts/test-linux-keychain.sh
set -euo pipefail
cd "$(dirname "$0")/.."

exe="$(cargo test -p sewana-app --no-run --message-format=json 2>/dev/null |
  python3 -c 'import json, sys
for line in sys.stdin:
    m = json.loads(line)
    if m.get("executable") and m["target"]["name"] == "sewana" and m["profile"]["test"]:
        print(m["executable"])' | tail -1)"
home="$(mktemp -d)"
trap 'rm -rf "$home"' EXIT
mkdir -m 700 "$home/run"

env -i PATH="$PATH" HOME="$home" XDG_RUNTIME_DIR="$home/run" XDG_DATA_HOME="$home/data" \
  dbus-run-session -- bash -c '
    printf test | gnome-keyring-daemon --unlock --components=secrets >/dev/null
    "$0" keychain_round_trip --ignored --nocapture' "$exe"
