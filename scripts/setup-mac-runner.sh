#!/bin/bash
# Register this Mac as a self-hosted GitHub Actions runner (device-farm + simulators).
# Usage: scripts/setup-mac-runner.sh [TOKEN]  (token: gh api -X POST repos/deepakpadamata/shoebox/actions/runners/registration-token --jq .token)
set -euo pipefail
TOKEN="${1:-$(gh api -X POST repos/deepakpadamata/shoebox/actions/runners/registration-token --jq .token)}"
VERSION=2.339.1
mkdir -p ~/actions-runner && cd ~/actions-runner
curl -fsSL -o actions.tar.gz "https://github.com/actions/runner/releases/download/v${VERSION}/actions-runner-osx-arm64-${VERSION}.tar.gz"
tar xzf actions.tar.gz
./config.sh --url https://github.com/deepakpadamata/shoebox --token "$TOKEN" --name mac-farm --labels self-hosted,macOS,ARM64 --unattended --work ~/actions-runner/work
./svc.sh install && ./svc.sh start
