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
# glibc, not musl: pyke ships no musl ONNX Runtime prebuilt, so the keeper
# static-links the CPU-only x86_64-unknown-linux-gnu dist (download-binaries).
export CUDA_HOME="${CUDA_HOME:-/opt/cuda}"
export ORT_CUDA_VERSION="${ORT_CUDA_VERSION:-13}"
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}" cargo build --release -p keeper --target x86_64-unknown-linux-gnu -j12
echo "== Android =="
(cd apps/desktop-mobile/src-tauri && cargo tauri android build --debug --apk --target aarch64 --features tauri-app)
