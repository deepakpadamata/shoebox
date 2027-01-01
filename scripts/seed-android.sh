#!/bin/bash
# Seed an Android Emulator camera roll (MediaStore) from the deterministic corpus.
# Usage: scripts/seed-android.sh [SERIAL]
set -euo pipefail
cargo run -q -p xtask -- camera-roll --out fixtures-out/camera-roll --seed 1 >/dev/null
SERIAL="${1:-emulator-5554}"
adb -s "$SERIAL" push fixtures-out/camera-roll/DCIM /sdcard/DCIM/
adb -s "$SERIAL" shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/DCIM/ >/dev/null
echo "seeded $SERIAL with 50 photos"
