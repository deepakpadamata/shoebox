#!/bin/sh
# Linux box (nest) only: Linux CLI keeper + Android.
# Requires: rust 1.100, Java 17, Android SDK + NDK 29.0.14206865 at ~/Android/Sdk.
set -eu
cd "$(dirname "$0")/.."
export JAVA_HOME="${JAVA_HOME:-$(dirname "$(dirname "$(readlink -f "$(which java)")")")}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
(cd apps/desktop-mobile/ui && npm ci && npm run build)
echo "== Linux CLI keeper =="
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}" cargo zigbuild --release -p keeper --target x86_64-unknown-linux-musl -j12
echo "== Android =="
(cd apps/desktop-mobile/src-tauri && cargo tauri android build --debug --apk --target aarch64 --features tauri-app)
