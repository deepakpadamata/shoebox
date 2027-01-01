#!/usr/bin/env bash
# Nightly real-device gate: nest keeper, S25, iPad, Mac. Each check is a
# health probe; any failure fails the farm. Secrets: NEST_HOST, ADB_SERIAL.
set -euo pipefail
fail=0
check() { echo "== $1"; shift; "$@" || fail=1; }
check "nest keeper" ssh -o ConnectTimeout=10 h4wke@192.168.0.2 'systemctl --user is-active shoebox-keeper && shoebox-keeper index status --json | grep -q running'
check "S25 app" adb -s "${ADB_SERIAL:-RZCY126LA5B}" shell pm list packages | grep -q dev.dpkp.shoebox
check "iPad" xcrun devicectl list devices | grep -qi ipad
check "mac app" pgrep -x Shoebox
exit $fail
