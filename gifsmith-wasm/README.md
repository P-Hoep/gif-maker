# Gifsmith for the web

**Live:** <https://gifsmith.pages.dev>

The browser version of Gifsmith, written in Rust and compiled to WebAssembly (`wasm32-unknown-unknown`). There is no server, Tauri runtime, FFmpeg, or JavaScript framework: the UI, media handling, GIF decoder, NeuQuant palette quantizer, Sierra/Bayer dithering, and frame-diff encoder all run in Wasm.

## Features

- **Client-side only** — videos and GIFs never leave the device.
- **Import videos, GIFs, or folders** — drag and drop anywhere, use the buttons, or press `⌘O` / `⇧⌘G` / `⇧⌘O`.
- **Edit existing GIFs** — imported GIFs are decoded in Rust (`gif` crate) with full disposal compositing and played on a live canvas so you can trim, crop, retitle, reverse, or boomerang them.
- **Sample clip** — **Try a sample clip** on the start screen loads a generated clip, so every feature can be tried without a file.
- **Trim & Crop** — drag timeline handles or press `I` / `O`; press `C` to drag a crop box with Free, Original, 1:1, 4:5, 16:9, or 9:16 aspect locks.
- **Motion** — Forward, Reverse, or Boomerang playback, plus Loop forever toggle.
- **Two-pass Rust GIF encoder** — global NeuQuant palette (`8–256` colors) with RGB555 LUT acceleration, Sierra Lite (`sierra2_4a`), Bayer 4×4, or None dithering, and bounding-box frame-diff optimization.
- **Title & credit overlays** — live preview and pixel-accurate export with Sans/Serif typography, Shadow or gradient Scrim, Top/Bottom placement, and 50%–160% text scale.
- **Persisted settings** — saved automatically to `localStorage`.

## Build & Run

Prerequisites:
- Rust with the `wasm32-unknown-unknown` target (`rustup target add wasm32-unknown-unknown`)
- `wasm-bindgen-cli` matching the crate version in `Cargo.toml`

Build the Wasm bundle:

```sh
cd gifsmith-wasm
./build.sh
```

Serve it locally with any static file server:

```sh
python3 -m http.server 8080
```

Then open <http://localhost:8080> in your browser.

## Tests

Run the Rust unit test suite (tests models, crop math, output dimensions, NeuQuant palette generation, Sierra/Bayer/None dithering, frame-diff optimization, and GIF encode/decode round-trip):

```sh
cd gifsmith-wasm
cargo test
```

## Deploy

The site is hosted on Cloudflare Pages (project `gifsmith`). With `wrangler` logged in:

```sh
./deploy.sh               # build, stage index.html/styles.css/favicon.svg/_headers/pkg into dist/, deploy
./deploy.sh --skip-build  # redeploy the existing pkg/
```

Set `PAGES_PROJECT` to deploy to a different Pages project. `dist/` and `target/` are git-ignored.

## Layout

```
index.html        Page shell; loads pkg/gifsmith_wasm.js
styles.css        All styling
favicon.svg       Brand mark (shared with the desktop app's icon master)
_headers          Cloudflare Pages response headers
src/app.rs        UI rendering, state, events
src/media.rs      Video/GIF import, frame extraction, sample clip
src/gif_encoder.rs  Palette, dithering, frame-diff GIF encoder
src/models.rs     Settings, crop and output-size math
```
