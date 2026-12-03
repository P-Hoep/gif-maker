#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

if command -v rustup >/dev/null 2>&1; then
  TOOLCHAIN_BIN="$(dirname "$(rustup which rustc)")"
  export PATH="$TOOLCHAIN_BIN:$PATH"
fi

WASM_BINDGEN="${WASM_BINDGEN:-$(command -v wasm-bindgen || echo "$HOME/.cargo/bin/wasm-bindgen")}"
if [ ! -x "$WASM_BINDGEN" ]; then
  echo "Error: wasm-bindgen CLI not found. Install it with: cargo install wasm-bindgen-cli" >&2
  exit 1
fi

echo "Building gifsmith-wasm (wasm32-unknown-unknown, release) with $(rustc --version)..."
cargo build --offline --target wasm32-unknown-unknown --release

echo "Generating WebAssembly bindings in pkg/..."
"$WASM_BINDGEN" \
  --target web \
  --out-dir pkg \
  --no-typescript \
  target/wasm32-unknown-unknown/release/gifsmith_wasm.wasm

./fetch-vendor.sh

ls -lh pkg/gifsmith_wasm_bg.wasm pkg/gifsmith_wasm.js

echo "Done! Serve this directory with any static HTTP server, e.g.:"
echo "  python3 -m http.server 8080"
