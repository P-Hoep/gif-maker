#!/usr/bin/env bash
# Build the Wasm bundle and publish the static site to Cloudflare Pages.
# Usage: ./deploy.sh [--skip-build]   (env: PAGES_PROJECT, default "gifsmith")
set -euo pipefail
cd "$(dirname "$0")"

PROJECT="${PAGES_PROJECT:-gifsmith}"

if [ "${1:-}" != "--skip-build" ]; then
  ./build.sh
fi

OUT="dist"
rm -rf "$OUT"
mkdir -p "$OUT/pkg"
cp index.html styles.css favicon.svg _headers "$OUT/"
cp pkg/gifsmith_wasm.js pkg/gifsmith_wasm_bg.wasm "$OUT/pkg/"

npx --yes wrangler pages deploy "$OUT" --project-name "$PROJECT" --branch main --commit-dirty=true
