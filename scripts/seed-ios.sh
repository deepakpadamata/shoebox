#!/bin/bash
# Seed an iOS Simulator camera roll from the deterministic corpus.
# Usage: scripts/seed-ios.sh [DEVICE]   (default: first available iPhone sim)
set -euo pipefail
cargo run -q -p xtask -- camera-roll --out fixtures-out/camera-roll --seed 1 >/dev/null
DEVICE="${1:-$(xcrun simctl list devices available | grep -o 'iPhone [^ (]*' | head -1)}"
xcrun simctl boot "$DEVICE" || true
xcrun simctl import "$DEVICE" fixtures-out/camera-roll/DCIM
echo "seeded $DEVICE with 50 photos"
