#!/usr/bin/env bash
# Fetches transformers.js (used by caption-worker.js) from npm, pinned and integrity-checked.
# The minified build isn't committed: GitHub push protection false-flags a string in it.
set -euo pipefail
cd "$(dirname "$0")"

VERSION="4.3.2"
INTEGRITY="sha512-V3+dqf3iWlRYJ9I9GreM3zGQd0lAXnnoPeddmkOQYWAEE4l/+Fi6p7tx/qVUJlKQgLXGim2W76rTOzz+eC0i7g=="
OUT="vendor/transformers-$VERSION.min.js"

[ -f "$OUT" ] && exit 0

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
curl -fsSL "https://registry.npmjs.org/@huggingface/transformers/-/transformers-$VERSION.tgz" -o "$TMP/pkg.tgz"
ACTUAL="sha512-$(openssl dgst -sha512 -binary "$TMP/pkg.tgz" | base64 | tr -d '\n')"
if [ "$ACTUAL" != "$INTEGRITY" ]; then
  echo "transformers.js tarball integrity mismatch" >&2
  exit 1
fi
tar -xzf "$TMP/pkg.tgz" -C "$TMP" package/dist/transformers.min.js
mkdir -p vendor
cp "$TMP/package/dist/transformers.min.js" "$OUT"
echo "Fetched $OUT"
