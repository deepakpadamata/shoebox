#!/usr/bin/env bash
# Flamegraph for a test or binary: scripts/flamegraph.sh <cargo test args...>
set -euo pipefail
cargo install flamegraph --locked >/dev/null 2>&1 || true
cargo flamegraph -- "$@" --test-threads 1 --nocapture
