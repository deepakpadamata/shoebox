#!/bin/bash
# Nightly real-device gate. Runs on the self-hosted Mac runner (scripts/setup-mac-runner.sh).
# Secrets: NEST_HOST (h4wke@192.168.0.2), ADB_SERIAL, SHOEBOX_FARM_SSH_KEY.
set -uo pipefail
fail=0
check() { echo "== $1"; shift; "$@" || fail=1; }
ssh -o ConnectTimeout=10 -o BatchMode=yes "${NEST_HOST:-h4wke@192.168.0.2}" 'systemctl --user is-active shoebox-keeper && shoebox-keeper index status --json | grep -q running' && echo "nest: ok" || { echo "nest: FAIL"; fail=1; }
# S25 via nest's adb (mDNS) — the Mac's own adb cannot reach it (Local Network Privacy).
ssh -o ConnectTimeout=10 "${NEST_HOST:-h4wke@192.168.0.2}" '~/Android/Sdk/platform-tools/adb devices | grep -q device && ~/Android/Sdk/platform-tools/adb shell pm list packages | grep -q dev.dpkp.shoebox' && echo "S25: ok" || { echo "S25: FAIL"; fail=1; }
xcrun devicectl list devices 2>/dev/null | grep -qi ipad && echo "iPad: ok" || { echo "iPad: not connected (ok for CI)"; }
pgrep -x Shoebox >/dev/null && echo "mac: ok" || echo "mac: not running (ok for CI)"
exit $fail
