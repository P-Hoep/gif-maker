#!/usr/bin/env bash
# Build the Wasm bundle and publish the static site to Cloudflare Pages.
# Usage: ./deploy.sh [--skip-build]
#   env: PAGES_PROJECT (default "gifsmith"), BRANCH (default "main" = production;
#        any other name publishes a preview at https://<branch>.<project>.pages.dev)
set -euo pipefail
cd "$(dirname "$0")"

PROJECT="${PAGES_PROJECT:-gifsmith}"
BRANCH="${BRANCH:-main}"

if [ "${1:-}" != "--skip-build" ]; then
  ./build.sh
fi

./fetch-vendor.sh

OUT="dist"
rm -rf "$OUT"
mkdir -p "$OUT/pkg"
cp index.html styles.css favicon.svg worker.js caption-worker.js _headers "$OUT/"
cp -R vendor "$OUT/"
cp pkg/gifsmith_wasm.js pkg/gifsmith_wasm_bg.wasm "$OUT/pkg/"
cp -R pkg/snippets "$OUT/pkg/"

npx --yes wrangler pages deploy "$OUT" --project-name "$PROJECT" --branch "$BRANCH" --commit-dirty=true
