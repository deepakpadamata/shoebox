#!/bin/bash
# Move the tart VM store to external storage when mounted (e.g. /Volumes/ShoeboxVMs).
# Usage: scripts/vm-mac-external.sh [VOLUME]
VOL="${1:-/Volumes/ShoeboxVMs}"
mkdir -p "$VOL/tart"
ln -sfn "$VOL/tart" ~/Library/Application\ Support/com.cirruslabs.tart
tart list
