#!/bin/sh
# Build the guides into site/guides, then deploy the one-page site to
# shoebox.dpkp.dev with wrangler (Cloudflare Workers static assets).
set -eu
cd "$(dirname "$0")/.."
python3 site/build.py
command -v wrangler >/dev/null || { echo "wrangler not installed: npm i -g wrangler && wrangler login"; exit 1; }
cd site
wrangler deploy
