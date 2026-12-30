#!/bin/sh
# No Tauri types in the core: AppCore must stay UniFFI-able.
set -eu
cd "$(dirname "$0")/.."
if grep -n "use tauri\|tauri::" apps/desktop-mobile/src-tauri/src/core.rs apps/desktop-mobile/src-tauri/src/types.rs; then
  echo "Tauri leaked into the core"; exit 1
fi
echo "core is native-ready"
