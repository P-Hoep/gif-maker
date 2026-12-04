# Gifsmith for the web

**Live:** <https://gifsmith.pages.dev>

The browser version of Gifsmith, written in Rust and compiled to WebAssembly (`wasm32-unknown-unknown`). There is no server, Tauri runtime, FFmpeg, or JavaScript framework: the UI, MP4 demuxing, GIF decoder, NeuQuant palette quantizer, Sierra/Bayer dithering, and frame-diff encoder all run in Wasm. A small JS module (`js/engine.js`) drives the browser APIs Rust can't reach directly: WebCodecs, Web Workers, WebGPU, and Web Audio.

## Features

- **Client-side only** — videos and GIFs never leave the device.
- **Import videos, GIFs, or folders** — drag and drop anywhere, use the buttons, or press `⌘O` / `⇧⌘G` / `⇧⌘O`.
- **Edit existing GIFs** — imported GIFs are decoded in Rust (`gif` crate) with full disposal compositing and played on a live canvas so you can trim, crop, retitle, reverse, or boomerang them.
- **Sample clip** — **Try a sample clip** on the start screen loads a generated clip, so every feature can be tried without a file.
- **Trim & Crop** — drag timeline handles or press `I` / `O`; press `C` to drag a crop box with Free, Original, 1:1, 4:5, 16:9, or 9:16 aspect locks.
- **Motion** — Forward, Reverse, or Boomerang playback, plus Loop forever toggle.
- **Two-pass Rust GIF encoder** — global NeuQuant palette (`8–256` colors) with RGB555 LUT acceleration, Sierra Lite (`sierra2_4a`), Bayer 4×4, or None dithering, and bounding-box frame-diff optimization.
- **Title & credit overlays** — live preview and pixel-accurate export with Sans/Serif typography, Shadow or gradient Scrim, Top/Bottom placement, and 50%–160% text scale.
- **Auto-captions** — transcribe the clip's speech with [Whisper](https://huggingface.co/onnx-community/whisper-tiny) (Tiny or Base, ONNX via transformers.js), edit the lines, and burn them into the GIF. Inference runs in a worker on WebGPU when available, otherwise Wasm. Audio never leaves the device; the model (~40–80 MB) downloads once from Hugging Face and is cached by the browser.
- **Fast export engine** — WebCodecs decoding, parallel quantize/LZW in Web Workers; see below.
- **Quality presets & live size estimate** — Small / Balanced / High set width, frame rate, colors and dithering in one click (any manual tweak shows as Custom). The export footer shows an estimated file size, calibrated against the clip's last real export, and warns above Discord's 10 MB and X's 15 MB GIF limits.
- **Persisted settings and library** — settings and open panel sections are saved to `localStorage`. Imported clips are kept in IndexedDB (in this browser only, never uploaded), with their trim, crop and captions, so they come back on the next visit. Removing a clip deletes its stored copy.

## Export engine

| Stage | How |
|---|---|
| Decode | MP4/MOV is demuxed in Rust (`src/mp4.rs`: edit lists, ctts, sync samples, rotation) and decoded with WebCodecs `VideoDecoder`. Other containers fall back to seeking a `<video>` element. |
| Palette | One global NeuQuant palette, sampled across all frames. |
| Quantize + dither | Per frame, in a pool of Web Workers (2–8), each running the same Wasm module. |
| Encode | Frame diff + LZW per frame in the workers, then assembled in order on the main thread. |

On an M-series Mac, a 5-second 1080p H.264 clip at 640px/15fps went from ~10.7 s to ~1.0 s (extract 9.1 s → 0.6 s, quantize 776 → 100 ms, encode 1141 → 170 ms). Output is byte-identical to the sequential encoder.

Debug flags (URL query): `?engine=legacy` (original pipeline), `?decode=seek`, `?workers=off`, `?gpu=on` (WGSL quantizer; bit-exact but slower than the worker pool on tested hardware, so off by default). Per-stage timings are logged to the console and stored in `window.__gifsmithLastExport`.

Wasm SIMD (`+simd128`) was measured and gave no gain, so it isn't enabled.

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
./deploy.sh               # build, stage the site into dist/, deploy
BRANCH=preview ./deploy.sh  # preview deployment at preview.gifsmith.pages.dev
./deploy.sh --skip-build  # redeploy the existing pkg/
```

Set `PAGES_PROJECT` to deploy to a different Pages project. `dist/` and `target/` are git-ignored.

## Layout

```
index.html        Page shell; loads pkg/gifsmith_wasm.js
styles.css        All styling
favicon.svg       Brand mark (shared with the desktop app's icon master)
design/           FigCraft source for the logo and UI facelift
_headers          Cloudflare Pages response headers
worker.js         Export worker (quantize / encode jobs)
caption-worker.js Whisper worker (transformers.js)
js/engine.js      WebCodecs decode, worker pool, WebGPU quantizer, audio + transcription
vendor/           transformers.js 4.3.2 (Apache-2.0), fetched and integrity-checked by fetch-vendor.sh
                  (run by build.sh/deploy.sh); ONNX Runtime Wasm loads from jsDelivr
src/app.rs        UI rendering, state, events
src/engine.rs     Fast export pipeline and stats
src/mp4.rs        MP4/MOV demuxer for WebCodecs
src/media.rs      Video/GIF import, legacy pipeline, text and caption rendering
src/gif_encoder.rs  Palette, dithering, frame-diff GIF encoder
src/models.rs     Settings, quality presets, size estimate, captions, crop and output-size math
src/library.rs    Library persistence (IndexedDB clip files + localStorage edits; see js/library.js)
```
