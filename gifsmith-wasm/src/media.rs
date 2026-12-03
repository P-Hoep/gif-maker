use crate::gif_encoder::{
    decode_gif_bytes, generate_demo_clip, playback_sequence, GifEncodeSession,
};
use crate::models::{
    output_dimensions, output_duration, safe_stem, AppSettings, ClipAsset, CropRect, ExportResult,
    MediaSource, TextStyle, TitlePosition, TrimRange, Typeface,
};
use js_sys::{Array, Function, Promise, Uint8Array};
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{Clamped, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, BlobPropertyBag, CanvasRenderingContext2d, Document, File, HtmlAnchorElement,
    HtmlCanvasElement, HtmlVideoElement, ImageData, Url,
};

pub const CANCELLED_ERROR: &str = "EXPORT_CANCELLED";

pub fn document() -> Result<Document, String> {
    web_sys::window()
        .and_then(|w| w.document())
        .ok_or_else(|| "Browser document is unavailable.".to_string())
}

/// Yields control back to the browser event loop so the UI repaints and stays responsive.
pub async fn yield_to_browser() {
    let promise = Promise::new(&mut |resolve, _reject| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0);
        } else {
            let _ = resolve.call0(&JsValue::NULL);
        }
    });
    let _ = JsFuture::from(promise).await;
}

pub fn create_canvas(width: u32, height: u32) -> Result<(HtmlCanvasElement, CanvasRenderingContext2d), String> {
    let doc = document()?;
    let canvas: HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(|_| "Couldn't create canvas element.".to_string())?
        .dyn_into()
        .map_err(|_| "Canvas cast failed.".to_string())?;
    canvas.set_width(width.max(1));
    canvas.set_height(height.max(1));
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(|_| "Couldn't get 2D canvas context.".to_string())?
        .ok_or_else(|| "2D canvas context unavailable.".to_string())?
        .dyn_into()
        .map_err(|_| "2D context cast failed.".to_string())?;
    Ok((canvas, ctx))
}

fn rgba_to_thumbnail(rgba: &[u8], width: u32, height: u32) -> Option<String> {
    let (src_canvas, src_ctx) = create_canvas(width, height).ok()?;
    let image_data =
        ImageData::new_with_u8_clamped_array_and_sh(Clamped(rgba), width, height).ok()?;
    src_ctx.put_image_data(&image_data, 0.0, 0.0).ok()?;

    let thumb_w = width.min(200).max(2);
    let thumb_h = ((thumb_w as f64 * height as f64 / width.max(1) as f64).round() as u32).max(2);
    let (thumb_canvas, thumb_ctx) = create_canvas(thumb_w, thumb_h).ok()?;
    thumb_ctx
        .draw_image_with_html_canvas_element_and_dw_and_dh(
            &src_canvas,
            0.0,
            0.0,
            thumb_w as f64,
            thumb_h as f64,
        )
        .ok()?;
    thumb_canvas.to_data_url_with_type("image/jpeg").ok()
}

pub fn create_demo_clip_asset(id: String) -> Result<ClipAsset, String> {
    let decoded = generate_demo_clip();
    let thumb_idx = (decoded.frames.len() / 4).min(decoded.frames.len().saturating_sub(1));
    let thumbnail = rgba_to_thumbnail(
        &decoded.frames[thumb_idx].rgba,
        decoded.width,
        decoded.height,
    );
    let approx_size = (decoded.width * decoded.height * decoded.frames.len() as u32 / 8) as u64;

    Ok(ClipAsset {
        id,
        name: "sunset-loop".to_string(),
        file_name: "sunset-loop.gif".to_string(),
        extension: "GIF".to_string(),
        duration: decoded.duration,
        width: decoded.width,
        height: decoded.height,
        fps: decoded.fps,
        codec: "GIF".to_string(),
        file_size: approx_size,
        thumbnail,
        source: MediaSource::Gif {
            frames: decoded.frames,
        },
    })
}

pub fn is_gif_file(file: &File) -> bool {
    let name = file.name().to_lowercase();
    let mime = file.type_().to_lowercase();
    name.ends_with(".gif") || mime == "image/gif"
}

pub fn is_supported_media_file(file: &File) -> bool {
    if is_gif_file(file) {
        return true;
    }
    let mime = file.type_().to_lowercase();
    if mime.starts_with("video/") {
        return true;
    }
    let name = file.name().to_lowercase();
    const EXTS: [&str; 12] = [
        ".mp4", ".m4v", ".mov", ".qt", ".webm", ".ogv", ".mkv", ".avi", ".mpg", ".mpeg", ".3gp",
        ".gif",
    ];
    EXTS.iter().any(|ext| name.ends_with(ext))
}

/// Imports a browser File (either GIF or Video) into a ClipAsset.
pub async fn import_file(file: File, id: String) -> Result<ClipAsset, String> {
    let file_name = file.name();
    let file_size = file.size() as u64;
    let stem = safe_stem(&file_name);
    let extension = file_name
        .rsplit('.')
        .next()
        .filter(|s| !s.is_empty() && *s != file_name)
        .unwrap_or("MP4")
        .to_uppercase();

    if is_gif_file(&file) {
        let array_buf = JsFuture::from(file.array_buffer())
            .await
            .map_err(|_| format!("Couldn't read {file_name}."))?;
        let bytes = Uint8Array::new(&array_buf).to_vec();
        let decoded = decode_gif_bytes(&bytes)?;
        let thumbnail = rgba_to_thumbnail(&decoded.frames[0].rgba, decoded.width, decoded.height);

        return Ok(ClipAsset {
            id,
            name: stem,
            file_name,
            extension: "GIF".to_string(),
            duration: decoded.duration,
            width: decoded.width,
            height: decoded.height,
            fps: decoded.fps,
            codec: "GIF".to_string(),
            file_size,
            thumbnail,
            source: MediaSource::Gif {
                frames: decoded.frames,
            },
        });
    }

    let object_url = Url::create_object_url_with_blob(&file)
        .map_err(|_| format!("Couldn't create a preview URL for {file_name}."))?;

    let probe_res = probe_video_element(&object_url, &file_name).await;
    let (width, height, duration, thumbnail) = match probe_res {
        Ok(meta) => meta,
        Err(err) => {
            let _ = Url::revoke_object_url(&object_url);
            return Err(err);
        }
    };

    let codec = if !file.type_().is_empty() {
        file.type_()
            .split('/')
            .nth(1)
            .unwrap_or(&extension)
            .to_uppercase()
    } else {
        extension.clone()
    };

    Ok(ClipAsset {
        id,
        name: stem,
        file_name,
        extension,
        duration,
        width,
        height,
        fps: 30.0,
        codec,
        file_size,
        thumbnail,
        source: MediaSource::Video { object_url },
    })
}

async fn probe_video_element(
    url: &str,
    file_name: &str,
) -> Result<(u32, u32, f64, Option<String>), String> {
    let doc = document()?;
    let video: HtmlVideoElement = doc
        .create_element("video")
        .map_err(|_| "Couldn't create video element.".to_string())?
        .dyn_into()
        .map_err(|_| "Video cast failed.".to_string())?;
    video.set_muted(true);
    video.set_preload("auto");
    let _ = video.set_attribute("playsinline", "");
    video.set_src(url);

    // Wait for loadeddata (metadata + first frame) or error.
    let load_promise = Promise::new(&mut |resolve, reject| {
        let on_loaded = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let on_error = Closure::once_into_js(move || {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("video_error"));
        });
        video.set_onloadeddata(Some(on_loaded.unchecked_ref::<Function>()));
        video.set_onerror(Some(on_error.unchecked_ref::<Function>()));
    });
    video.load();

    JsFuture::from(load_promise).await.map_err(|_| {
        format!(
            "Your browser couldn't decode {file_name}. Try an MP4 (H.264), WebM, MOV, or GIF file."
        )
    })?;

    video.set_onloadeddata(None);
    video.set_onerror(None);

    let width = video.video_width();
    let height = video.video_height();
    let duration = video.duration();
    if width == 0 || height == 0 || !duration.is_finite() || duration <= 0.0 {
        return Err(format!("{file_name} doesn't appear to have a valid video track."));
    }

    // Seek slightly forward to grab a representative thumbnail.
    let seek_time = (duration * 0.12).min(1.5).min((duration - 0.05).max(0.0));
    if seek_time > 0.05 {
        let _ = seek_video(&video, seek_time).await;
    }

    let thumb_w = width.min(200).max(2);
    let thumb_h = ((thumb_w as f64 * height as f64 / width as f64).round() as u32).max(2);
    let thumbnail = create_canvas(thumb_w, thumb_h).ok().and_then(|(c, ctx)| {
        ctx.draw_image_with_html_video_element_and_dw_and_dh(
            &video,
            0.0,
            0.0,
            thumb_w as f64,
            thumb_h as f64,
        )
        .ok()?;
        c.to_data_url_with_type("image/jpeg").ok()
    });

    Ok((width, height, duration, thumbnail))
}

pub(crate) async fn seek_video(video: &HtmlVideoElement, target_time: f64) -> Result<(), String> {
    if (video.current_time() - target_time).abs() < 0.002 && video.ready_state() >= 2 {
        return Ok(());
    }
    let promise = Promise::new(&mut |resolve, reject| {
        let on_seeked = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let on_error = Closure::once_into_js(move || {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("seek_error"));
        });
        video.set_onseeked(Some(on_seeked.unchecked_ref::<Function>()));
        video.set_onerror(Some(on_error.unchecked_ref::<Function>()));
    });
    video.set_current_time(target_time);
    let res = JsFuture::from(promise).await;
    video.set_onseeked(None);
    video.set_onerror(None);
    res.map(|_| ())
        .map_err(|_| "Couldn't seek video while extracting frames.".to_string())
}

/// Renders the title and credit overlay directly onto the export Canvas 2D context,
/// matching the live preview's typography, margins, shadow, and gradient scrim.
const SANS_STACK: &str = r#"Arial, "Helvetica Neue", Helvetica, sans-serif"#;
const SERIF_STACK: &str = r#"Georgia, "Times New Roman", serif"#;

pub fn render_text_overlay(
    ctx: &CanvasRenderingContext2d,
    width: f64,
    height: f64,
    settings: &AppSettings,
) {
    let title = settings.title_text.trim();
    let credit = settings.credit_text.trim();
    if title.is_empty() && credit.is_empty() {
        return;
    }

    let scale = settings.text_scale as f64 / 100.0;
    let margin_x = (width * 0.065).clamp(10.0, 96.0);
    let margin_y = (height * 0.06).clamp(8.0, 72.0);
    let max_text_width = (width - margin_x * 2.0).max(40.0);

    let title_size = (height * 0.083 * scale).clamp(9.0, 150.0);
    let credit_size = (height * 0.039 * scale).clamp(7.5, 64.0);

    let font_family = match settings.typeface {
        Typeface::Serif => SERIF_STACK,
        Typeface::Sans => SANS_STACK,
    };

    let title_on_top = settings.title_position == TitlePosition::Top;

    // Optional gradient scrim behind text regions.
    if settings.text_style == TextStyle::Scrim {
        let top_has_text = if title_on_top {
            !title.is_empty()
        } else {
            !credit.is_empty()
        };
        let bottom_has_text = if title_on_top {
            !credit.is_empty()
        } else {
            !title.is_empty()
        };
        let scrim_h = (height * 0.36).clamp(1.0, height);
        if top_has_text {
            let grad = ctx.create_linear_gradient(0.0, 0.0, 0.0, scrim_h);
            let _ = grad.add_color_stop(0.0, "rgba(0,0,0,0.66)");
            let _ = grad.add_color_stop(0.55, "rgba(0,0,0,0.20)");
            let _ = grad.add_color_stop(1.0, "rgba(0,0,0,0.0)");
            ctx.set_fill_style_canvas_gradient(&grad);
            ctx.fill_rect(0.0, 0.0, width, scrim_h);
        }
        if bottom_has_text {
            let grad = ctx.create_linear_gradient(0.0, height, 0.0, height - scrim_h);
            let _ = grad.add_color_stop(0.0, "rgba(0,0,0,0.66)");
            let _ = grad.add_color_stop(0.55, "rgba(0,0,0,0.20)");
            let _ = grad.add_color_stop(1.0, "rgba(0,0,0,0.0)");
            ctx.set_fill_style_canvas_gradient(&grad);
            ctx.fill_rect(0.0, height - scrim_h, width, scrim_h);
        }
    }

    ctx.save();
    ctx.set_text_align("center");
    ctx.set_text_baseline("top");
    ctx.set_shadow_color("rgba(0, 0, 0, 0.92)");
    ctx.set_shadow_offset_x(0.0);
    ctx.set_shadow_offset_y((height / 500.0).clamp(1.0, 5.0));
    ctx.set_shadow_blur((height * 0.012).clamp(2.0, 14.0));

    let draw_block = |ctx: &CanvasRenderingContext2d,
                      text: &str,
                      weight: &str,
                      initial_size: f64,
                      color: &str,
                      at_top: bool| {
        if text.is_empty() {
            return;
        }
        let (lines, size) = fit_canvas_lines(ctx, weight, font_family, text, initial_size, max_text_width, 3);
        if lines.is_empty() {
            return;
        }
        let lh = size * 1.22;
        let total_h = lines.len() as f64 * lh;
        let start_y = if at_top {
            margin_y
        } else {
            (height - margin_y - total_h).max(margin_y)
        };
        ctx.set_font(&format!("{weight} {size:.2}px {font_family}"));
        ctx.set_fill_style_str(color);
        for (i, line) in lines.iter().enumerate() {
            let y = start_y + i as f64 * lh;
            let _ = ctx.fill_text(line, width / 2.0, y);
        }
    };

    draw_block(
        ctx,
        title,
        "700",
        title_size,
        "rgba(255, 250, 242, 0.97)",
        title_on_top,
    );
    draw_block(
        ctx,
        credit,
        "400",
        credit_size,
        "rgba(255, 248, 238, 0.84)",
        !title_on_top,
    );

    ctx.restore();
}

/// Height (px) of the title/credit block drawn at the bottom edge, including its margin,
/// measured the same way `render_text_overlay` lays it out. 0 when nothing sits at the bottom.
pub fn bottom_text_extent(ctx: &CanvasRenderingContext2d, width: f64, height: f64, settings: &AppSettings) -> f64 {
    let scale = settings.text_scale as f64 / 100.0;
    let (text, weight, size) = match settings.title_position {
        TitlePosition::Bottom => (settings.title_text.trim(), "700", (height * 0.083 * scale).clamp(9.0, 150.0)),
        TitlePosition::Top => (settings.credit_text.trim(), "400", (height * 0.039 * scale).clamp(7.5, 64.0)),
    };
    if text.is_empty() {
        return 0.0;
    }
    let family = match settings.typeface {
        Typeface::Sans => SANS_STACK,
        Typeface::Serif => SERIF_STACK,
    };
    let margin_x = (width * 0.065).clamp(10.0, 96.0);
    let margin_y = (height * 0.06).clamp(8.0, 72.0);
    ctx.save();
    let (lines, size) = fit_canvas_lines(ctx, weight, family, text, size, (width - margin_x * 2.0).max(40.0), 3);
    ctx.restore();
    margin_y + lines.len() as f64 * size * 1.22
}

/// Where captions sit: bottom, unless a title/credit already occupies the bottom edge.
pub fn caption_at_top(settings: &AppSettings) -> bool {
    let title = !settings.title_text.trim().is_empty();
    let credit = !settings.credit_text.trim().is_empty();
    let bottom_used = match settings.title_position {
        TitlePosition::Top => credit,
        TitlePosition::Bottom => title,
    };
    let top_used = match settings.title_position {
        TitlePosition::Top => title,
        TitlePosition::Bottom => credit,
    };
    bottom_used && !top_used
}

/// Caption font size in px for a frame height (shared with the live preview).
pub fn caption_font_size(height: f64, settings: &AppSettings) -> f64 {
    (height * 0.056 * settings.text_scale as f64 / 100.0).clamp(8.0, 96.0)
}

/// Draws one caption (white text on a rounded translucent box) onto a transparent canvas.
pub fn render_caption(ctx: &CanvasRenderingContext2d, width: f64, height: f64, text: &str, settings: &AppSettings) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let family = r#"Arial, "Helvetica Neue", Helvetica, sans-serif"#;
    let max_w = (width * 0.86).max(40.0);
    let (lines, size) = fit_canvas_lines(ctx, "600", family, text, caption_font_size(height, settings), max_w, 3);
    if lines.is_empty() {
        return;
    }
    ctx.save();
    ctx.set_font(&format!("600 {size:.2}px {family}"));
    ctx.set_text_align("center");
    ctx.set_text_baseline("middle");
    let lh = size * 1.28;
    let pad_x = size * 0.45;
    let pad_y = size * 0.22;
    let block_h = lines.len() as f64 * lh + pad_y * 2.0;
    let margin = (height * 0.055).clamp(6.0, 64.0);
    let top = if caption_at_top(settings) {
        margin
    } else {
        // Sit above any bottom title/credit rather than on top of it.
        let lift = bottom_text_extent(ctx, width, height, settings);
        let bottom = if lift > 0.0 { lift + margin * 0.5 } else { margin };
        (height - bottom - block_h).max(margin)
    };
    let widest = lines.iter().map(|l| measure_canvas_text(ctx, l)).fold(0.0, f64::max);
    let box_w = (widest + pad_x * 2.0).min(width - 4.0);
    let left = (width - box_w) / 2.0;
    let r = (size * 0.28).min(block_h / 2.0);
    ctx.begin_path();
    ctx.move_to(left + r, top);
    let _ = ctx.arc_to(left + box_w, top, left + box_w, top + block_h, r);
    let _ = ctx.arc_to(left + box_w, top + block_h, left, top + block_h, r);
    let _ = ctx.arc_to(left, top + block_h, left, top, r);
    let _ = ctx.arc_to(left, top, left + box_w, top, r);
    ctx.close_path();
    ctx.set_fill_style_str("rgba(0, 0, 0, 0.66)");
    ctx.fill();
    ctx.set_fill_style_str("#ffffff");
    for (i, line) in lines.iter().enumerate() {
        let y = top + pad_y + lh * (i as f64 + 0.5);
        let _ = ctx.fill_text(line, width / 2.0, y);
    }
    ctx.restore();
}

fn measure_canvas_text(ctx: &CanvasRenderingContext2d, text: &str) -> f64 {
    ctx.measure_text(text).map(|m| m.width()).unwrap_or(0.0)
}

fn wrap_canvas_text(ctx: &CanvasRenderingContext2d, text: &str, max_width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let para = para.trim();
        if para.is_empty() {
            continue;
        }
        let mut current = String::new();
        for word in para.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if measure_canvas_text(ctx, &candidate) <= max_width {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            if measure_canvas_text(ctx, word) <= max_width {
                current = word.to_string();
            } else {
                let mut chunk = String::new();
                for ch in word.chars() {
                    let test = format!("{chunk}{ch}");
                    if !chunk.is_empty() && measure_canvas_text(ctx, &test) > max_width {
                        lines.push(chunk);
                        chunk = ch.to_string();
                    } else {
                        chunk = test;
                    }
                }
                current = chunk;
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

fn fit_canvas_lines(
    ctx: &CanvasRenderingContext2d,
    weight: &str,
    font_family: &str,
    text: &str,
    initial_size: f64,
    max_width: f64,
    max_lines: usize,
) -> (Vec<String>, f64) {
    let min_size = (initial_size * 0.58).max(6.0).min(initial_size);
    let mut size = initial_size;
    loop {
        ctx.set_font(&format!("{weight} {size:.2}px {font_family}"));
        let mut lines = wrap_canvas_text(ctx, text, max_width);
        if lines.len() <= max_lines || size <= min_size + 0.05 {
            if lines.len() > max_lines {
                lines.truncate(max_lines);
                if let Some(last) = lines.last_mut() {
                    while !last.is_empty()
                        && measure_canvas_text(ctx, &format!("{}…", last.trim_end())) > max_width
                    {
                        last.pop();
                    }
                    *last = format!("{}…", last.trim_end());
                }
            }
            return (lines, size);
        }
        size = (size * 0.91).max(min_size);
    }
}

/// Waits until a `<video>` element has its first frame (or fails to load).
pub(crate) async fn wait_for_loaded_data(video: &HtmlVideoElement) -> Result<(), String> {
    let v = video.clone();
    let ready = Promise::new(&mut |resolve, reject| {
        let on_loaded = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let on_err = Closure::once_into_js(move || {
            let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("err"));
        });
        v.set_onloadeddata(Some(on_loaded.unchecked_ref::<Function>()));
        v.set_onerror(Some(on_err.unchecked_ref::<Function>()));
    });
    video.load();
    let res = JsFuture::from(ready).await;
    video.set_onloadeddata(None);
    video.set_onerror(None);
    res.map(|_| ()).map_err(|_| "Couldn't load the source video for export.".to_string())
}

/// Exports a clip to GIF. Uses the fast pipeline (WebCodecs, Web Workers, optional WebGPU)
/// unless `?engine=legacy` is set; see `engine.rs`. Captions are burned in by the fast
/// pipeline only (the legacy pipeline exists for A/B comparison).
pub async fn export_clip_to_gif<F>(
    clip: &ClipAsset,
    trim: TrimRange,
    crop: Option<CropRect>,
    settings: &AppSettings,
    captions: &[crate::models::CaptionSegment],
    cancelled: Rc<Cell<bool>>,
    on_progress: F,
) -> Result<ExportResult, String>
where
    F: FnMut(&str, Option<f64>, &str) + 'static,
{
    let opts = crate::engine::EngineOptions::from_location();
    if opts.legacy {
        return export_clip_legacy(clip, trim, crop, settings, cancelled, on_progress).await;
    }
    let progress: Rc<std::cell::RefCell<dyn FnMut(&str, Option<f64>, &str)>> =
        Rc::new(std::cell::RefCell::new(on_progress));
    crate::engine::export_fast(clip, trim, crop, settings, captions, cancelled, progress, opts).await
}

/// The original single-threaded pipeline (seek per frame, per-frame text rendering,
/// sequential quantize + LZW). Kept for A/B comparison via `?engine=legacy`.
async fn export_clip_legacy<F>(
    clip: &ClipAsset,
    trim: TrimRange,
    crop: Option<CropRect>,
    settings: &AppSettings,
    cancelled: Rc<Cell<bool>>,
    mut on_progress: F,
) -> Result<ExportResult, String>
where
    F: FnMut(&str, Option<f64>, &str),
{
    let mut stats = crate::engine::ExportStats::new();
    stats.note("engine", "legacy");
    let settings = settings.normalized();
    let trim_start = trim.start.clamp(0.0, clip.duration);
    let trim_end = trim.end.clamp(trim_start, clip.duration);
    let clip_duration = trim_end - trim_start;
    if clip_duration < 0.08 {
        return Err("The selected trim is too short. Choose at least a tenth of a second.".to_string());
    }

    let pixel_crop = crop.and_then(|c| c.to_pixels(clip.width.max(2), clip.height.max(2)));
    let (sx, sy, sw, sh) = match pixel_crop {
        Some(p) => (p.x as f64, p.y as f64, p.width as f64, p.height as f64),
        None => (0.0, 0.0, clip.width as f64, clip.height as f64),
    };
    let (out_w, out_h) = output_dimensions(clip.width, clip.height, &settings, crop);
    let out_dur = output_duration(TrimRange { start: trim_start, end: trim_end }, settings.playback);
    let sample_count = ((clip_duration * settings.fps as f64).round() as usize).max(1);

    on_progress("analyzing", Some(2.0), "Extracting frames from your clip…");
    yield_to_browser().await;

    let (_out_canvas, out_ctx) = create_canvas(out_w, out_h)?;
    let mut extracted_frames: Vec<Vec<u8>> = Vec::with_capacity(sample_count);

    match &clip.source {
        MediaSource::Video { object_url } => {
            let doc = document()?;
            let video: HtmlVideoElement = doc
                .create_element("video")
                .map_err(|_| "Couldn't create video element for export.".to_string())?
                .dyn_into()
                .map_err(|_| "Video cast failed.".to_string())?;
            video.set_muted(true);
            video.set_preload("auto");
            let _ = video.set_attribute("playsinline", "");
            video.set_src(object_url);

            let ready = Promise::new(&mut |resolve, reject| {
                let on_loaded = Closure::once_into_js(move || {
                    let _ = resolve.call0(&JsValue::NULL);
                });
                let on_err = Closure::once_into_js(move || {
                    let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("err"));
                });
                video.set_onloadeddata(Some(on_loaded.unchecked_ref::<Function>()));
                video.set_onerror(Some(on_err.unchecked_ref::<Function>()));
            });
            video.load();
            JsFuture::from(ready)
                .await
                .map_err(|_| "Couldn't load the source video for export.".to_string())?;
            video.set_onloadeddata(None);
            video.set_onerror(None);

            for i in 0..sample_count {
                if cancelled.get() {
                    return Err(CANCELLED_ERROR.to_string());
                }
                let t = if sample_count == 1 {
                    trim_start
                } else {
                    (trim_start + (i as f64 / settings.fps as f64)).min((trim_end - 0.002).max(trim_start))
                };
                seek_video(&video, t).await?;

                out_ctx.clear_rect(0.0, 0.0, out_w as f64, out_h as f64);
                out_ctx
                    .draw_image_with_html_video_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                        &video,
                        sx,
                        sy,
                        sw,
                        sh,
                        0.0,
                        0.0,
                        out_w as f64,
                        out_h as f64,
                    )
                    .map_err(|_| "Failed drawing video frame to canvas.".to_string())?;

                render_text_overlay(&out_ctx, out_w as f64, out_h as f64, &settings);

                let img_data = out_ctx
                    .get_image_data(0.0, 0.0, out_w as f64, out_h as f64)
                    .map_err(|_| "Couldn't read frame pixels from canvas.".to_string())?;
                extracted_frames.push(img_data.data().0);

                let pct = 4.0 + (i as f64 / sample_count as f64) * 34.0;
                on_progress(
                    "analyzing",
                    Some(pct),
                    &format!("Extracting frame {} of {}…", i + 1, sample_count),
                );
                if i % 2 == 0 {
                    yield_to_browser().await;
                }
            }
        }
        MediaSource::Gif { frames } => {
            let (src_canvas, src_ctx) = create_canvas(clip.width, clip.height)?;
            for i in 0..sample_count {
                if cancelled.get() {
                    return Err(CANCELLED_ERROR.to_string());
                }
                let t = trim_start + (i as f64 / settings.fps as f64);
                let src_frame = frames
                    .iter()
                    .find(|f| t >= f.start_time && t < f.end_time)
                    .or_else(|| frames.last())
                    .ok_or_else(|| "Source GIF has no frames.".to_string())?;

                let img_data = ImageData::new_with_u8_clamped_array_and_sh(
                    Clamped(&src_frame.rgba),
                    clip.width,
                    clip.height,
                )
                .map_err(|_| "Couldn't load GIF frame.".to_string())?;
                src_ctx
                    .put_image_data(&img_data, 0.0, 0.0)
                    .map_err(|_| "Couldn't render GIF frame.".to_string())?;

                out_ctx.clear_rect(0.0, 0.0, out_w as f64, out_h as f64);
                out_ctx
                    .draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
                        &src_canvas,
                        sx,
                        sy,
                        sw,
                        sh,
                        0.0,
                        0.0,
                        out_w as f64,
                        out_h as f64,
                    )
                    .map_err(|_| "Couldn't scale GIF frame.".to_string())?;

                render_text_overlay(&out_ctx, out_w as f64, out_h as f64, &settings);

                let out_data = out_ctx
                    .get_image_data(0.0, 0.0, out_w as f64, out_h as f64)
                    .map_err(|_| "Couldn't read scaled GIF pixels.".to_string())?;
                extracted_frames.push(out_data.data().0);

                let pct = 4.0 + (i as f64 / sample_count as f64) * 34.0;
                on_progress(
                    "analyzing",
                    Some(pct),
                    &format!("Preparing frame {} of {}…", i + 1, sample_count),
                );
                if i % 3 == 0 {
                    yield_to_browser().await;
                }
            }
        }
    }

    if cancelled.get() {
        return Err(CANCELLED_ERROR.to_string());
    }

    stats.mark("extract");
    on_progress("analyzing", Some(42.0), "Building an optimized color palette…");
    yield_to_browser().await;

    let mut session = GifEncodeSession::new(
        &extracted_frames,
        out_w as u16,
        out_h as u16,
        settings.fps,
        settings.colors,
        settings.dither,
        settings.optimize,
        settings.loop_forever,
    )?;

    if cancelled.get() {
        return Err(CANCELLED_ERROR.to_string());
    }

    stats.mark("palette");
    let sequence = playback_sequence(extracted_frames.len(), settings.playback);
    let total_out_frames = sequence.len();

    on_progress("rendering", Some(46.0), "Encoding frames…");
    yield_to_browser().await;

    for (out_idx, frame_idx) in sequence.into_iter().enumerate() {
        if cancelled.get() {
            return Err(CANCELLED_ERROR.to_string());
        }
        session.push_rgba_frame(&extracted_frames[frame_idx])?;
        let pct = 46.0 + ((out_idx + 1) as f64 / total_out_frames.max(1) as f64) * 50.0;
        on_progress(
            "rendering",
            Some(pct),
            &format!("Encoding frame {} of {}…", out_idx + 1, total_out_frames),
        );
        if out_idx % 2 == 0 {
            yield_to_browser().await;
        }
    }

    on_progress("finalizing", Some(98.0), "Finishing up…");
    yield_to_browser().await;

    let gif_bytes = session.finish()?;
    stats.mark("encode");
    let file_size = gif_bytes.len() as u64;
    stats.note("frames", format!("{}→{}", extracted_frames.len(), total_out_frames));
    stats.note("bytes", file_size.to_string());
    stats.publish();
    let blob_url = bytes_to_gif_blob_url(&gif_bytes)?;
    let file_name = format!("{}.gif", safe_stem(&clip.file_name));

    on_progress("done", Some(100.0), "GIF ready");

    Ok(ExportResult {
        blob_url,
        file_name,
        file_size,
        width: out_w,
        height: out_h,
        duration: out_dur,
        frame_count: total_out_frames as u32,
    })
}

pub fn bytes_to_gif_blob_url(bytes: &[u8]) -> Result<String, String> {
    let uint8 = Uint8Array::from(bytes);
    let parts = Array::new();
    parts.push(&uint8.buffer());
    let bag = BlobPropertyBag::new();
    bag.set_type("image/gif");
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &bag)
        .map_err(|_| "Couldn't create GIF Blob.".to_string())?;
    Url::create_object_url_with_blob(&blob)
        .map_err(|_| "Couldn't create object URL for GIF.".to_string())
}

pub fn trigger_download(blob_url: &str, file_name: &str) -> Result<(), String> {
    let doc = document()?;
    let anchor: HtmlAnchorElement = doc
        .create_element("a")
        .map_err(|_| "Couldn't create download link.".to_string())?
        .dyn_into()
        .map_err(|_| "Anchor cast failed.".to_string())?;
    anchor.set_href(blob_url);
    anchor.set_download(file_name);
    if let Some(body) = doc.body() {
        let _ = body.append_child(&anchor);
        anchor.click();
        let _ = body.remove_child(&anchor);
    } else {
        anchor.click();
    }
    Ok(())
}

pub fn open_in_new_tab(blob_url: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.open_with_url_and_target(blob_url, "_blank");
    }
}
