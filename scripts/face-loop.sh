#!/bin/sh
# Fast face iteration: only shoebox-ml + its fixtures, no keeper/node build.
# Usage: scripts/face-loop.sh [host]   (default h4wke@192.168.0.2)
set -e
HOST=${1:-h4wke@192.168.0.2}
rsync -a --exclude target --exclude .git --exclude 'models/build' . "$HOST":~/shoebox/
ssh "$HOST" 'cd ~/shoebox && time cargo test -p shoebox-ml --test faces --lib 2>&1 | tail -20'
