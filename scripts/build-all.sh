#!/bin/sh
# Build every platform locally (unsigned). See docs/notes/builds.md.
set -eu
cd "$(dirname "$0")/.."
(cd apps/desktop-mobile/ui && npm ci && npm run build)
echo "== Linux CLI keeper =="
cargo zigbuild --release -p keeper --target x86_64-unknown-linux-musl 2>/dev/null || cargo build --release -p keeper --target x86_64-unknown-linux-musl
if [ "$(uname -s)" = Darwin ]; then
  echo "== macOS universal =="
  (cd apps/desktop-mobile/src-tauri && cargo tauri build --target universal-apple-darwin --features tauri-app --config tauri.models.conf.json)
  echo "== iOS =="
  (cd apps/desktop-mobile/src-tauri && cargo tauri ios build --debug --target aarch64-sim || cargo tauri ios build --debug)
fi
echo "== Android =="
(cd apps/desktop-mobile/src-tauri && cargo tauri android build --debug --apk --target aarch64 --features tauri-app)
