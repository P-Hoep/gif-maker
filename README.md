<p align="center"><img src="src-tauri/icons/source.svg" width="72" alt="" /></p>

# Gifsmith

Convert video clips to optimized GIFs. Trim, crop, set playback direction, add a caption, and export.

Gifsmith ships in two forms:

| | Web | macOS |
|---|---|---|
| **Where** | **[gifsmith.pages.dev](https://gifsmith.pages.dev)** | Native app (`release/`) |
| **Engine** | Rust compiled to WebAssembly | Rust + Tauri 2, system FFmpeg |
| **Install** | None. Files never leave the browser. | Requires FFmpeg |
| **Source** | [`gifsmith-wasm/`](gifsmith-wasm/) | `src/`, `src-tauri/` |

## Web version

The web version is a self-contained Rust/Wasm app with no server and no JavaScript framework. GIF decoding, NeuQuant palette quantization, Sierra/Bayer dithering, and frame-diff encoding all run client-side. It supports MP4, MOV, WebM, OGV (whatever the browser can decode) and GIF input, and includes a sample clip for trying it without a file. Exports use WebCodecs and a Web Worker pool (about 10× faster than frame seeking), and speech can be auto-captioned on-device with Whisper (ONNX) and burned into the GIF.

```sh
cd gifsmith-wasm
./build.sh                       # cargo build + wasm-bindgen into pkg/
python3 -m http.server 8080      # then open http://localhost:8080
cargo test                       # encoder, crop math, round-trip tests
./deploy.sh                      # build and publish to Cloudflare Pages
```

Requirements: Rust with the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` matching the version pinned in `gifsmith-wasm/Cargo.toml`. Deploying needs `wrangler` logged in to Cloudflare. See [`gifsmith-wasm/README.md`](gifsmith-wasm/README.md) for details.

## macOS app

The rest of this document covers the native app, which uses the system FFmpeg for broader codec support.

### Features

- **Import your way** — file picker (`⌘O`), folder picker (`⇧⌘O`), GIF picker (`⇧⌘G`), or drag and drop onto the window.
- **Edit existing GIFs** — import a GIF and Gifsmith converts it back into an editable clip, so you can trim it, change its playback, retitle it, and export a fresh GIF.
- **Trim** — drag the round-trip handles or use `I` / `O` to set in and out points at the playhead.
- **Crop** — press `C` (or the **Crop** button) to drag a crop box over the frame. Choose a free crop or lock to Original, 1:1, 4:5, 16:9, or 9:16. Arrow keys nudge the box; `Return` finishes. The preview, output size, and width presets all follow the crop.
- **Forward, reverse, or boomerang** — reverse playback or play forward-then-back with one click.
- **Title and credit text** — type a title and credit line, place them at the top or bottom, choose sans or serif, and pick a soft shadow or gradient scrim. A live preview shows the exact placement.
- **Size and palette controls** — output width (with source-aware presets), frame rate, color count, dithering method (Sierra, Bayer, or none), and frame-diff optimization. Two-pass `palettegen` / `paletteuse` keeps gradients clean and files small.
- **Remembers everything** — all settings, including the output folder, are saved between sessions.
- **Per-clip results** — switch between imported clips and preview each exported GIF.
- **Native touches** — macOS overlay title bar, Finder reveal, and export progress that can be cancelled mid-render.

### Requirements

- macOS 11 or later
- [FFmpeg](https://ffmpeg.org) (with `ffmpeg` and `ffprobe` on your `PATH`, or in `/opt/homebrew/bin` / `/usr/local/bin`)

  ```sh
  brew install ffmpeg
  ```

  Gifsmith checks for FFmpeg at launch and shows an install hint if it can't be found. The app intentionally uses the system FFmpeg rather than bundling a large binary.

- For development: Node 20.19+ and Rust 1.77.2+

### Development

```sh
npm install
npm run tauri dev
```

The Vite frontend runs on <http://localhost:1420>; Tauri opens the native window.

Run the Rust tests (they generate a short test clip with FFmpeg):

```sh
cd src-tauri && cargo test
```

### Building the macOS app

```sh
npm run tauri build
```

The `.app` and `.dmg` are written to:

```
src-tauri/target/release/bundle/macos/Gifsmith.app
src-tauri/target/release/bundle/dmg/Gifsmith_1.0.0_*.dmg
```

The current build is also copied to the repository-root `release/` folder for easy access:

```
release/Gifsmith_1.0.0_aarch64.dmg
release/Gifsmith.app
```

The bundle is unsigned, so first launch may require right-click → Open.

### Using Gifsmith

1. Import a clip with the **Add** buttons, `⌘O`, or by dropping a video onto the window.
2. Choose a moment with the trim timeline. Press `Space` to preview, `I` / `O` to set the selection.
3. Optionally press `C` to crop to part of the frame.
4. Pick **Forward**, **Reverse**, or **Boomerang** under Motion.
5. Adjust width, frame rate, colors, and dithering. The summary shows the output dimensions, length, and frame count.
6. Add optional title and credit text.
7. Choose where to save (the source folder is the default) and press **Export GIF** (`⌘⏎`). Press `Esc` to cancel.

Supported inputs: `mp4`, `m4v`, `mov`, `qt`, `mkv`, `webm`, `avi`, `mpg`, `mpeg`, `m2v`, `wmv`, `flv`, `3gp`, and `gif`. If a codec can't be previewed in the webview, Gifsmith still exports it through FFmpeg.

### Settings

Settings are stored as JSON and written atomically after each change:

```
~/Library/Application Support/com.gifsmith.app/settings.json
```

Deleting that file restores the defaults.

## Project layout

```
src/                    React frontend
  components/           Title bar, library, preview, inspector, controls
  lib/format.ts         Formatting and output-size helpers
  App.tsx               Application state, import/export flow
src-tauri/src/
  lib.rs                Tauri commands and app setup
  ffmpeg.rs             Two-pass GIF pipeline, reverse/boomerang, progress and cancellation
  media.rs              FFprobe import, thumbnails, folder scanning
  overlay.rs            Title/credit PNG rendering
  settings.rs           Persisted settings
src-tauri/icons/        App icons (master is source.svg; regenerate with `npx tauri icon`)
gifsmith-wasm/          Web version (Rust/Wasm, deployed to Cloudflare Pages)
```

## Notes

- Text is rendered into a transparent PNG in Rust and composited by FFmpeg, so it works with FFmpeg builds that lack `drawtext`.
- Exports never overwrite an existing GIF; a numbered name is chosen instead.
- FFmpeg processes are launched directly with argument arrays — no shell interpolation of user paths.
