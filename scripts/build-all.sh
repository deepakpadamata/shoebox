#!/bin/sh
# Build every platform: macOS + iOS here, Linux CLI + Android on nest.
set -eu
cd "$(dirname "$0")/.."
sh scripts/build-mac.sh
ssh h4wke@192.168.0.2 'cd ~/shoebox && sh scripts/build-nest.sh'
