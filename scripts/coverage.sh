#!/usr/bin/env bash
# Line coverage gate: installs cargo-llvm-cov if missing, runs the workspace
# and fails under the floor. Usage: scripts/coverage.sh [FLOOR%]
set -euo pipefail
FLOOR="${1:-60}"
command -v cargo-llvm-cov >/dev/null || cargo install cargo-llvm-cov --locked
cargo llvm-cov --workspace --fail-under-lines "$FLOOR" --summary-only
