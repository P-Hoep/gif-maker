//! Fast export pipeline.
//!
//! 1. Frames: WebCodecs `VideoDecoder` over a demuxed MP4/MOV (no per-frame seeks), falling
//!    back to `<video>` seeking. Frames stay in JS memory as `Uint8ClampedArray`s.
//! 2. Palette: NeuQuant over sampled pixels (one frame copied into Wasm at a time).
//! 3. Quantize: once per *source* frame (Boomerang reuses them) on a Web Worker pool, or
//!    on the GPU for Bayer / no dithering when enabled, or on the main thread as a fallback.
//! 4. Encode: frame diff + LZW per output frame, in parallel on the pool.
//! 5. Assemble: pre-compressed frames written in order.
//!
//! URL flags for testing: `?engine=legacy`, `?decode=seek`, `?workers=off`,
//! `?gpu=on|off`. Every export logs per-stage timings to the console and stores
//! them on `window.__gifsmithLastExport`.

use crate::dither_to_u8;
use crate::gif_encoder::{
    bayer_spread, encode_indexed_frame, playback_sequence, quantize_frame, EncodedFrame,
    GifAssembler, PaletteLut, PaletteSampler,
};
use crate::media::{
    bytes_to_gif_blob_url, create_canvas, document, render_caption, render_text_overlay,
    seek_video, yield_to_browser, CANCELLED_ERROR,
};
use crate::models::{
    output_dimensions, output_duration, safe_stem, AppSettings, CaptionModel, CaptionSegment,
    ClipAsset, CropRect, DitherMode, ExportResult, MediaSource, TrimRange,
};
use crate::mp4;
use js_sys::{Array, Function, Object, Reflect, Uint8Array, Uint8ClampedArray};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlVideoElement, ImageData};

#[wasm_bindgen(module = "/js/engine.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = urlByteLength)]
    async fn url_byte_length(url: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = readUrlRange)]
    async fn read_url_range(url: &str, start: f64, end: f64) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = poolSize)]
    async fn pool_size() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = poolQuantize)]
    #[allow(clippy::too_many_arguments)]
    async fn pool_quantize(
        frames: &Array,
        width: u32,
        height: u32,
        dither: u8,
        palette: &[u8],
        color_count: u32,
        lut: &[u8],
        on_progress: &Function,
        is_cancelled: &Function,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = poolEncode)]
    async fn pool_encode(
        indices: &Array,
        sequence: &[u32],
        width: u32,
        height: u32,
        transparent: i32,
        on_progress: &Function,
        is_cancelled: &Function,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = gpuAvailable)]
    async fn gpu_available() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = gpuQuantize)]
    #[allow(clippy::too_many_arguments)]
    async fn gpu_quantize(
        frames: &Array,
        width: u32,
        height: u32,
        mode: u32,
        spread: f32,
        lut: &[u8],
        on_progress: &Function,
        is_cancelled: &Function,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = decodeVideoFrames)]
    #[allow(clippy::too_many_arguments)]
    async fn decode_video_frames(
        config: &JsValue,
        chunks: &Array,
        targets_us: &[f64],
        crop: &[f64],
        out_w: u32,
        out_h: u32,
        rotation: u32,
        overlay: &JsValue,
        captions: &Array,
        on_progress: &Function,
        is_cancelled: &Function,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = transcribeClip)]
    async fn transcribe_clip(
        url: &str,
        start: f64,
        end: f64,
        model: &str,
        language: &str,
        on_progress: &Function,
    ) -> Result<JsValue, JsValue>;
}

/// Transcribes `[start, end]` of a clip's audio with Whisper. `on_progress(stage, fraction, detail)`
/// gets fraction < 0 when unknown.
pub async fn transcribe(
    url: &str,
    start: f64,
    end: f64,
    model: CaptionModel,
    language: &str,
    on_progress: &Closure<dyn FnMut(String, f64, String)>,
) -> Result<Vec<CaptionSegment>, String> {
    let v = transcribe_clip(url, start, end, model.repo(), language, on_progress.as_ref().unchecked_ref())
        .await
        .map_err(js_err)?;
    let arr: Array = v.unchecked_into();
    let mut out = Vec::new();
    for item in arr.iter() {
        let get = |k: &str| Reflect::get(&item, &k.into()).ok();
        let (Some(s), Some(e), Some(t)) = (
            get("start").and_then(|v| v.as_f64()),
            get("end").and_then(|v| v.as_f64()),
            get("text").and_then(|v| v.as_string()),
        ) else {
            continue;
        };
        out.push(CaptionSegment { start: s, end: e, text: t });
    }
    Ok(out)
}

/* ------------------------------------------------------------------ */
/* Options and stats                                                   */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Toggle {
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy)]
pub struct EngineOptions {
    pub legacy: bool,
    pub webcodecs: bool,
    pub workers: bool,
    pub gpu: Toggle,
}

impl EngineOptions {
    pub fn from_location() -> Self {
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        let get = |key: &str| -> Option<String> {
            search
                .trim_start_matches('?')
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.to_ascii_lowercase())
        };
        let off = |key: &str| matches!(get(key).as_deref(), Some("off" | "0" | "false"));
        Self {
            legacy: get("engine").as_deref() == Some("legacy"),
            webcodecs: get("decode").as_deref() != Some("seek"),
            workers: !off("workers"),
            gpu: match get("gpu").as_deref() {
                Some("on" | "1" | "true") => Toggle::On,
                Some("off" | "0" | "false") => Toggle::Off,
                _ => Toggle::Auto,
            },
        }
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = info)]
    fn console_info(s: &JsValue);
}

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or_else(js_sys::Date::now)
}

/// Per-stage wall-clock timings for one export.
pub struct ExportStats {
    start: f64,
    last: f64,
    stages: Vec<(&'static str, f64)>,
    notes: Vec<(&'static str, String)>,
}

impl ExportStats {
    pub fn new() -> Self {
        let t = now_ms();
        Self {
            start: t,
            last: t,
            stages: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn mark(&mut self, stage: &'static str) {
        let t = now_ms();
        self.stages.push((stage, t - self.last));
        self.last = t;
    }

    pub fn note(&mut self, key: &'static str, value: impl Into<String>) {
        self.notes.push((key, value.into()));
    }

    /// Logs a summary and stores it on `window.__gifsmithLastExport`.
    pub fn publish(&self) {
        let total = now_ms() - self.start;
        let mut obj = serde_json::Map::new();
        let mut parts = Vec::new();
        for (k, v) in &self.stages {
            obj.insert(format!("{k}Ms"), serde_json::json!((v * 10.0).round() / 10.0));
            parts.push(format!("{k} {v:.0}ms"));
        }
        obj.insert("totalMs".into(), serde_json::json!((total * 10.0).round() / 10.0));
        for (k, v) in &self.notes {
            obj.insert((*k).into(), serde_json::json!(v));
        }
        let notes: Vec<String> = self.notes.iter().map(|(k, v)| format!("{k}={v}")).collect();
        console_info(&JsValue::from_str(&format!(
            "[gifsmith] export {total:.0}ms · {} · {}",
            parts.join(" · "),
            notes.join(" ")
        )));
        if let (Some(w), Ok(json)) = (
            web_sys::window(),
            js_sys::JSON::parse(&serde_json::Value::Object(obj).to_string()),
        ) {
            let _ = Reflect::set(&w, &JsValue::from_str("__gifsmithLastExport"), &json);
        }
    }
}

/* ------------------------------------------------------------------ */
/* Helpers                                                             */
/* ------------------------------------------------------------------ */

type Progress = Rc<RefCell<dyn FnMut(&str, Option<f64>, &str)>>;

fn js_err(e: JsValue) -> String {
    if e.as_string().as_deref() == Some(CANCELLED_ERROR) {
        return CANCELLED_ERROR.to_string();
    }
    e.dyn_ref::<js_sys::Error>()
        .map(|err| String::from(err.message()))
        .or_else(|| e.as_string())
        .unwrap_or_else(|| format!("{e:?}"))
}

fn cancel_fn(cancelled: &Rc<Cell<bool>>) -> Closure<dyn FnMut() -> bool> {
    let c = cancelled.clone();
    Closure::new(move || c.get())
}

/// Progress callback for a JS loop over `total` items, mapped into `[from, to]` percent.
fn progress_fn(
    progress: &Progress,
    stage: &'static str,
    verb: &'static str,
    total: usize,
    from: f64,
    to: f64,
) -> Closure<dyn FnMut(f64)> {
    let p = progress.clone();
    Closure::new(move |done: f64| {
        let pct = from + (done / total.max(1) as f64) * (to - from);
        (p.borrow_mut())(
            stage,
            Some(pct),
            &format!("{verb} frame {} of {}…", done as usize, total),
        );
    })
}

pub fn readback_canvas(
    width: u32,
    height: u32,
) -> Result<(HtmlCanvasElement, CanvasRenderingContext2d), String> {
    let doc = document()?;
    let canvas: HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(|_| "Couldn't create canvas element.".to_string())?
        .dyn_into()
        .map_err(|_| "Canvas cast failed.".to_string())?;
    canvas.set_width(width.max(1));
    canvas.set_height(height.max(1));
    let opts = Object::new();
    let _ = Reflect::set(&opts, &"willReadFrequently".into(), &JsValue::TRUE);
    let ctx: CanvasRenderingContext2d = canvas
        .get_context_with_context_options("2d", &opts)
        .map_err(|_| "Couldn't get 2D canvas context.".to_string())?
        .ok_or_else(|| "2D canvas context unavailable.".to_string())?
        .dyn_into()
        .map_err(|_| "2D context cast failed.".to_string())?;
    Ok((canvas, ctx))
}

/// Pixels of an ImageData as a JS-owned array (web-sys' `data()` would copy into Wasm).
fn image_pixels(img: &ImageData) -> Result<Uint8ClampedArray, String> {
    Reflect::get(img, &"data".into())
        .map_err(|_| "Couldn't read frame pixels.".to_string())
        .map(|v| v.unchecked_into())
}

/// Title / credit overlay rendered once per export instead of once per frame.
fn render_overlay(out_w: u32, out_h: u32, settings: &AppSettings) -> Result<Option<HtmlCanvasElement>, String> {
    if settings.title_text.trim().is_empty() && settings.credit_text.trim().is_empty() {
        return Ok(None);
    }
    let (canvas, ctx) = create_canvas(out_w, out_h)?;
    render_text_overlay(&ctx, out_w as f64, out_h as f64, settings);
    Ok(Some(canvas))
}

/* ------------------------------------------------------------------ */
/* Frame extraction                                                    */
/* ------------------------------------------------------------------ */

struct FrameJob<'a> {
    clip: &'a ClipAsset,
    targets: Vec<f64>,
    crop: (f64, f64, f64, f64),
    out_w: u32,
    out_h: u32,
    overlay: Option<HtmlCanvasElement>,
    /// (start s, end s, canvas) per caption, drawn over frames whose target time is inside.
    captions: Vec<(f64, f64, HtmlCanvasElement)>,
}

impl FrameJob<'_> {
    fn caption_index(&self, t: f64) -> Option<usize> {
        self.captions.iter().rposition(|(s, e, _)| t >= *s && t < *e)
    }

    fn draw_overlays(&self, ctx: &CanvasRenderingContext2d, t: f64) {
        if let Some(o) = &self.overlay {
            let _ = ctx.draw_image_with_html_canvas_element(o, 0.0, 0.0);
        }
        if let Some(i) = self.caption_index(t) {
            let _ = ctx.draw_image_with_html_canvas_element(&self.captions[i].2, 0.0, 0.0);
        }
    }
}

fn render_caption_canvases(
    segments: &[CaptionSegment],
    out_w: u32,
    out_h: u32,
    settings: &AppSettings,
) -> Result<Vec<(f64, f64, HtmlCanvasElement)>, String> {
    let mut out = Vec::new();
    for seg in segments.iter().filter(|s| !s.text.trim().is_empty() && s.end > s.start) {
        let (canvas, ctx) = create_canvas(out_w, out_h)?;
        render_caption(&ctx, out_w as f64, out_h as f64, &seg.text, settings);
        out.push((seg.start, seg.end, canvas));
    }
    Ok(out)
}

async fn extract_webcodecs(
    job: &FrameJob<'_>,
    url: &str,
    trim: TrimRange,
    progress: &Progress,
    cancelled: &Rc<Cell<bool>>,
) -> Result<(Array, String), String> {
    let total = url_byte_length(url).await.map_err(js_err)?.as_f64().unwrap_or(0.0) as u64;

    // Locate moov among the top-level boxes without reading media data.
    let mut offset = 0u64;
    let mut moov: Option<Vec<u8>> = None;
    while offset + 8 <= total {
        let head = read_url_range(url, offset as f64, (offset + 16).min(total) as f64)
            .await
            .map_err(js_err)?;
        let head = Uint8Array::new(&head).to_vec();
        let (kind, header_len, size) =
            mp4::top_level_box_header(&head).ok_or_else(|| "Not an MP4/MOV file.".to_string())?;
        let size = if size == 0 { total - offset } else { size };
        if size < header_len {
            return Err("Invalid MP4 box.".to_string());
        }
        if &kind == b"moov" {
            let bytes = read_url_range(url, (offset + header_len) as f64, (offset + size) as f64)
                .await
                .map_err(js_err)?;
            moov = Some(Uint8Array::new(&bytes).to_vec());
            break;
        }
        offset += size;
    }
    let track = mp4::parse_moov(&moov.ok_or_else(|| "No moov box (not an MP4/MOV?).".to_string())?)?;

    if track.display_size() != (job.clip.width, job.clip.height) {
        return Err(format!(
            "Track size {:?} differs from the video's display size {}x{}.",
            track.display_size(),
            job.clip.width,
            job.clip.height
        ));
    }

    let (s, e) = track.sample_range_for(trim.start, trim.end);
    let samples = &track.samples[s..e];
    let span_start = samples.iter().map(|x| x.offset).min().unwrap_or(0);
    let span_end = samples.iter().map(|x| x.offset + x.size as u64).max().unwrap_or(0);
    if span_end <= span_start || span_end > total {
        return Err("Sample data lies outside the file.".to_string());
    }
    if span_end - span_start > 1_500_000_000 {
        return Err("Selection is too large to decode in one pass.".to_string());
    }
    let data = Uint8Array::new(
        &read_url_range(url, span_start as f64, span_end as f64)
            .await
            .map_err(js_err)?,
    );

    let chunks = Array::new();
    for smp in samples {
        let o = Object::new();
        let begin = (smp.offset - span_start) as u32;
        let _ = Reflect::set(&o, &"data".into(), &data.subarray(begin, begin + smp.size));
        let _ = Reflect::set(&o, &"timestamp".into(), &track.to_micros(smp.pts).round().into());
        let _ = Reflect::set(
            &o,
            &"duration".into(),
            &track.to_micros(smp.duration as i64).round().into(),
        );
        let _ = Reflect::set(&o, &"key".into(), &smp.keyframe.into());
        chunks.push(&o);
    }

    let config = Object::new();
    let _ = Reflect::set(&config, &"codec".into(), &track.codec.as_str().into());
    let _ = Reflect::set(&config, &"codedWidth".into(), &track.coded_width.into());
    let _ = Reflect::set(&config, &"codedHeight".into(), &track.coded_height.into());
    if let Some(desc) = &track.description {
        let _ = Reflect::set(&config, &"description".into(), &Uint8Array::from(desc.as_slice()));
    }

    let targets_us: Vec<f64> = job.targets.iter().map(|t| t * 1_000_000.0).collect();
    let (sx, sy, sw, sh) = job.crop;
    let overlay: JsValue = job.overlay.clone().map(JsValue::from).unwrap_or(JsValue::NULL);
    let captions = Array::new();
    for (start, end, canvas) in &job.captions {
        let o = Object::new();
        let _ = Reflect::set(&o, &"start".into(), &(start * 1_000_000.0).into());
        let _ = Reflect::set(&o, &"end".into(), &(end * 1_000_000.0).into());
        let _ = Reflect::set(&o, &"canvas".into(), canvas);
        captions.push(&o);
    }
    let on_progress = progress_fn(progress, "analyzing", "Decoding", job.targets.len(), 4.0, 38.0);
    let is_cancelled = cancel_fn(cancelled);
    let frames = decode_video_frames(
        &config,
        &chunks,
        &targets_us,
        &[sx, sy, sw, sh],
        job.out_w,
        job.out_h,
        track.rotation,
        &overlay,
        &captions,
        on_progress.as_ref().unchecked_ref(),
        is_cancelled.as_ref().unchecked_ref(),
    )
    .await
    .map_err(js_err)?;
    Ok((frames.unchecked_into(), format!("webcodecs:{}", track.codec)))
}

async fn extract_by_seeking(
    job: &FrameJob<'_>,
    url: &str,
    progress: &Progress,
    cancelled: &Rc<Cell<bool>>,
) -> Result<Array, String> {
    let video: HtmlVideoElement = document()?
        .create_element("video")
        .map_err(|_| "Couldn't create video element for export.".to_string())?
        .dyn_into()
        .map_err(|_| "Video cast failed.".to_string())?;
    video.set_muted(true);
    video.set_preload("auto");
    let _ = video.set_attribute("playsinline", "");
    video.set_src(url);
    crate::media::wait_for_loaded_data(&video).await?;

    let (_canvas, ctx) = readback_canvas(job.out_w, job.out_h)?;
    let frames = Array::new();
    let n = job.targets.len();
    let (sx, sy, sw, sh) = job.crop;
    for (i, &t) in job.targets.iter().enumerate() {
        if cancelled.get() {
            return Err(CANCELLED_ERROR.to_string());
        }
        seek_video(&video, t).await?;
        ctx.clear_rect(0.0, 0.0, job.out_w as f64, job.out_h as f64);
        ctx.draw_image_with_html_video_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            &video, sx, sy, sw, sh, 0.0, 0.0, job.out_w as f64, job.out_h as f64,
        )
        .map_err(|_| "Failed drawing video frame to canvas.".to_string())?;
        job.draw_overlays(&ctx, t);
        let img = ctx
            .get_image_data(0.0, 0.0, job.out_w as f64, job.out_h as f64)
            .map_err(|_| "Couldn't read frame pixels from canvas.".to_string())?;
        let px = image_pixels(&img)?;
        frames.push(&px);
        (progress.borrow_mut())(
            "analyzing",
            Some(4.0 + (i as f64 / n as f64) * 34.0),
            &format!("Extracting frame {} of {}…", i + 1, n),
        );
        if i % 4 == 0 {
            yield_to_browser().await;
        }
    }
    Ok(frames)
}

async fn extract_gif(
    job: &FrameJob<'_>,
    frames_src: &[crate::models::DecodedGifFrame],
    progress: &Progress,
    cancelled: &Rc<Cell<bool>>,
) -> Result<Array, String> {
    let (src_canvas, src_ctx) = create_canvas(job.clip.width, job.clip.height)?;
    let (_canvas, ctx) = readback_canvas(job.out_w, job.out_h)?;
    let frames = Array::new();
    let n = job.targets.len();
    let (sx, sy, sw, sh) = job.crop;
    let mut last_src: Option<(usize, Option<usize>)> = None;
    let mut last_px: Option<Uint8ClampedArray> = None;
    for (i, &t) in job.targets.iter().enumerate() {
        if cancelled.get() {
            return Err(CANCELLED_ERROR.to_string());
        }
        let idx = frames_src
            .iter()
            .position(|f| t >= f.start_time && t < f.end_time)
            .unwrap_or(frames_src.len().saturating_sub(1));
        // Consecutive targets often hit the same GIF frame (and caption): reuse its pixels.
        let key = (idx, job.caption_index(t));
        if let (Some(prev), Some(px)) = (last_src, &last_px) {
            if prev == key {
                frames.push(&px.slice(0, px.length()));
                continue;
            }
        }
        let src = frames_src.get(idx).ok_or_else(|| "Source GIF has no frames.".to_string())?;
        let img = ImageData::new_with_u8_clamped_array_and_sh(Clamped(&src.rgba), job.clip.width, job.clip.height)
            .map_err(|_| "Couldn't load GIF frame.".to_string())?;
        src_ctx
            .put_image_data(&img, 0.0, 0.0)
            .map_err(|_| "Couldn't render GIF frame.".to_string())?;
        ctx.clear_rect(0.0, 0.0, job.out_w as f64, job.out_h as f64);
        ctx.draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            &src_canvas, sx, sy, sw, sh, 0.0, 0.0, job.out_w as f64, job.out_h as f64,
        )
        .map_err(|_| "Couldn't scale GIF frame.".to_string())?;
        job.draw_overlays(&ctx, t);
        let out = ctx
            .get_image_data(0.0, 0.0, job.out_w as f64, job.out_h as f64)
            .map_err(|_| "Couldn't read scaled GIF pixels.".to_string())?;
        let px = image_pixels(&out)?;
        frames.push(&px);
        last_src = Some(key);
        last_px = Some(px);
        (progress.borrow_mut())(
            "analyzing",
            Some(4.0 + (i as f64 / n as f64) * 34.0),
            &format!("Preparing frame {} of {}…", i + 1, n),
        );
        if i % 8 == 0 {
            yield_to_browser().await;
        }
    }
    Ok(frames)
}

/* ------------------------------------------------------------------ */
/* Pipeline                                                            */
/* ------------------------------------------------------------------ */

pub async fn export_fast(
    clip: &ClipAsset,
    trim: TrimRange,
    crop: Option<CropRect>,
    settings: &AppSettings,
    captions: &[CaptionSegment],
    cancelled: Rc<Cell<bool>>,
    progress: Progress,
    opts: EngineOptions,
) -> Result<ExportResult, String> {
    let mut stats = ExportStats::new();
    let report = |stage: &str, pct: f64, msg: &str| (progress.borrow_mut())(stage, Some(pct), msg);
    let check = |c: &Rc<Cell<bool>>| {
        if c.get() {
            Err(CANCELLED_ERROR.to_string())
        } else {
            Ok(())
        }
    };

    let settings = settings.normalized();
    let trim_start = trim.start.clamp(0.0, clip.duration);
    let trim_end = trim.end.clamp(trim_start, clip.duration);
    let clip_duration = trim_end - trim_start;
    if clip_duration < 0.08 {
        return Err("The selected trim is too short. Choose at least a tenth of a second.".to_string());
    }
    let pixel_crop = crop.and_then(|c| c.to_pixels(clip.width.max(2), clip.height.max(2)));
    let crop_rect = match pixel_crop {
        Some(p) => (p.x as f64, p.y as f64, p.width as f64, p.height as f64),
        None => (0.0, 0.0, clip.width as f64, clip.height as f64),
    };
    let (out_w, out_h) = output_dimensions(clip.width, clip.height, &settings, crop);
    let out_dur = output_duration(TrimRange { start: trim_start, end: trim_end }, settings.playback);
    let sample_count = ((clip_duration * settings.fps as f64).round() as usize).max(1);
    let targets: Vec<f64> = (0..sample_count)
        .map(|i| {
            if sample_count == 1 {
                trim_start
            } else {
                (trim_start + i as f64 / settings.fps as f64).min((trim_end - 0.002).max(trim_start))
            }
        })
        .collect();

    report("analyzing", 2.0, "Preparing…");
    // Boot the worker pool while frames are being decoded (it's memoized in JS).
    if opts.workers {
        wasm_bindgen_futures::spawn_local(async {
            let _ = pool_size().await;
        });
    }
    yield_to_browser().await;

    let job = FrameJob {
        clip,
        targets,
        crop: crop_rect,
        out_w,
        out_h,
        overlay: render_overlay(out_w, out_h, &settings)?,
        captions: if settings.burn_captions {
            render_caption_canvases(captions, out_w, out_h, &settings)?
        } else {
            Vec::new()
        },
    };
    if !job.captions.is_empty() {
        stats.note("captions", job.captions.len().to_string());
    }

    // 1. Frames
    let frames: Array = match &clip.source {
        MediaSource::Video { object_url } => {
            let mut result = None;
            if opts.webcodecs {
                match extract_webcodecs(&job, object_url, TrimRange { start: trim_start, end: trim_end }, &progress, &cancelled).await {
                    Ok((frames, label)) => {
                        stats.note("decoder", label);
                        result = Some(frames);
                    }
                    Err(e) if e == CANCELLED_ERROR => return Err(e),
                    Err(e) => {
                        console_info(&format!("[gifsmith] WebCodecs path unavailable, seeking instead: {e}").into());
                        stats.note("decoderFallback", e);
                    }
                }
            }
            match result {
                Some(f) => f,
                None => {
                    stats.note("decoder", "seek");
                    extract_by_seeking(&job, object_url, &progress, &cancelled).await?
                }
            }
        }
        MediaSource::Gif { frames } => {
            stats.note("decoder", "gif");
            extract_gif(&job, frames, &progress, &cancelled).await?
        }
    };
    check(&cancelled)?;
    stats.mark("extract");
    let n = frames.length() as usize;
    let frame_px = (out_w * out_h) as usize;

    // 2. Palette from sampled pixels, copying one frame into Wasm at a time.
    report("analyzing", 40.0, "Building an optimized color palette…");
    yield_to_browser().await;
    let mut sampler = PaletteSampler::new(n * frame_px);
    let mut scratch = vec![0u8; frame_px * 4];
    for f in frames.iter() {
        f.unchecked_ref::<Uint8ClampedArray>().copy_to(&mut scratch);
        sampler.push_frame(&scratch);
    }
    let lut = PaletteLut::from_samples(sampler.finish(), settings.colors, settings.optimize);
    stats.mark("palette");
    check(&cancelled)?;

    let workers = if opts.workers {
        pool_size().await.ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as usize
    } else {
        0
    };
    stats.note("workers", workers.to_string());

    // 3. Quantize each source frame once.
    report("rendering", 45.0, "Mapping colors…");
    let use_gpu = settings.dither != DitherMode::Sierra
        && match opts.gpu {
            Toggle::Off => false,
            Toggle::On => true,
            // Measured slower than the worker pool at GIF sizes (upload + readback
            // outweigh the lookup work), so WebGPU is opt-in via ?gpu=on.
            Toggle::Auto => false,
        }
        && gpu_available().await.ok().and_then(|v| v.as_bool()).unwrap_or(false);

    let mut indices: Option<Array> = None;
    if use_gpu {
        let mode = if settings.dither == DitherMode::Bayer { 1 } else { 2 };
        let on_progress = progress_fn(&progress, "rendering", "Mapping colors for", n, 45.0, 70.0);
        let is_cancelled = cancel_fn(&cancelled);
        match gpu_quantize(
            &frames,
            out_w,
            out_h,
            mode,
            bayer_spread(lut.color_count),
            lut.lut_bytes(),
            on_progress.as_ref().unchecked_ref(),
            is_cancelled.as_ref().unchecked_ref(),
        )
        .await
        {
            Ok(v) => {
                stats.note("quantizer", "webgpu");
                indices = Some(v.unchecked_into());
            }
            Err(e) if js_err(e.clone()) == CANCELLED_ERROR => return Err(CANCELLED_ERROR.to_string()),
            Err(e) => stats.note("gpuFallback", js_err(e)),
        }
    }
    if indices.is_none() && workers > 0 {
        let on_progress = progress_fn(&progress, "rendering", "Mapping colors for", n, 45.0, 70.0);
        let is_cancelled = cancel_fn(&cancelled);
        let palette = &lut.palette[..lut.color_count * 3];
        let v = pool_quantize(
            &frames,
            out_w,
            out_h,
            dither_to_u8(settings.dither),
            palette,
            lut.color_count as u32,
            lut.lut_bytes(),
            on_progress.as_ref().unchecked_ref(),
            is_cancelled.as_ref().unchecked_ref(),
        )
        .await
        .map_err(js_err)?;
        stats.note("quantizer", format!("workers×{workers}"));
        indices = Some(v.unchecked_into());
    }
    let indices = match indices {
        Some(i) => i,
        None => {
            stats.note("quantizer", "main-thread");
            let out = Array::new();
            for (i, f) in frames.iter().enumerate() {
                check(&cancelled)?;
                f.unchecked_ref::<Uint8ClampedArray>().copy_to(&mut scratch);
                let idx = quantize_frame(&scratch, out_w as usize, out_h as usize, &lut, settings.dither);
                out.push(&Uint8Array::from(idx.as_slice()));
                report("rendering", 45.0 + (i as f64 / n as f64) * 25.0, &format!("Mapping colors for frame {} of {}…", i + 1, n));
                if i % 2 == 0 {
                    yield_to_browser().await;
                }
            }
            out
        }
    };
    drop(scratch);
    drop(frames);
    stats.mark("quantize");
    check(&cancelled)?;

    // 4. Frame diff + LZW per output frame.
    let sequence: Vec<u32> = playback_sequence(n, settings.playback)
        .into_iter()
        .map(|i| i as u32)
        .collect();
    let total_out = sequence.len();
    let transparent = if settings.optimize { lut.transparent_index } else { None };
    let encoded: Array = if workers > 0 {
        let on_progress = progress_fn(&progress, "rendering", "Encoding", total_out, 70.0, 96.0);
        let is_cancelled = cancel_fn(&cancelled);
        stats.note("encoder", format!("workers×{workers}"));
        pool_encode(
            &indices,
            &sequence,
            out_w,
            out_h,
            transparent.map(|t| t as i32).unwrap_or(-1),
            on_progress.as_ref().unchecked_ref(),
            is_cancelled.as_ref().unchecked_ref(),
        )
        .await
        .map_err(js_err)?
        .unchecked_into()
    } else {
        stats.note("encoder", "main-thread");
        let out = Array::new();
        let mut prev: Option<Vec<u8>> = None;
        for (k, &i) in sequence.iter().enumerate() {
            check(&cancelled)?;
            let cur = indices.get(i).unchecked_into::<Uint8Array>().to_vec();
            let enc = encode_indexed_frame(&cur, prev.as_deref(), out_w as usize, out_h as usize, transparent);
            out.push(&Uint8Array::from(enc.to_bytes().as_slice()));
            prev = Some(cur);
            report("rendering", 70.0 + (k as f64 / total_out as f64) * 26.0, &format!("Encoding frame {} of {}…", k + 1, total_out));
            if k % 2 == 0 {
                yield_to_browser().await;
            }
        }
        out
    };
    stats.mark("encode");
    check(&cancelled)?;

    // 5. Assemble
    report("finalizing", 97.0, "Writing the GIF…");
    yield_to_browser().await;
    let mut asm = GifAssembler::new(out_w as u16, out_h as u16, &lut.palette, settings.fps, settings.loop_forever)?;
    for rec in encoded.iter() {
        let bytes = rec.unchecked_into::<Uint8Array>().to_vec();
        asm.push(&EncodedFrame::from_bytes(&bytes)?)?;
    }
    let gif_bytes = asm.finish()?;
    let file_size = gif_bytes.len() as u64;
    let blob_url = bytes_to_gif_blob_url(&gif_bytes)?;
    stats.mark("assemble");
    stats.note("frames", format!("{n}→{total_out}"));
    stats.note("size", format!("{out_w}x{out_h}"));
    stats.note("bytes", file_size.to_string());
    stats.publish();

    report("done", 100.0, "GIF ready");
    Ok(ExportResult {
        blob_url,
        file_name: format!("{}.gif", safe_stem(&clip.file_name)),
        file_size,
        width: out_w,
        height: out_h,
        duration: out_dur,
        frame_count: total_out as u32,
    })
}
