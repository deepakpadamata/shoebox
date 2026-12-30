#!/bin/sh
# Mac only: macOS universal + iOS. (Android + Linux CLI: build-nest.sh)
set -eu
cd "$(dirname "$0")/.."
(cd apps/desktop-mobile/ui && npm ci && npm run build)
echo "== macOS universal =="
(cd apps/desktop-mobile/src-tauri && cargo tauri build --target universal-apple-darwin --features tauri-app --config tauri.models.conf.json)
echo "== iOS =="
(cd apps/desktop-mobile/src-tauri && cargo tauri ios build --debug --target aarch64 --features tauri-app --ci)
