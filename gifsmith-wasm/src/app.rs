use crate::icons;
use crate::media::{self, CANCELLED_ERROR};
use crate::models::{
    caption_at, estimate_gif_bytes, exceeded_limit, QualityPreset, centered_crop, cropped_source_size, drag_crop, format_bytes, format_dimensions,
    format_duration, output_dimensions, output_duration, ActiveJob, AppSettings, CaptionModel,
    CAPTION_LANGUAGES,
    CaptionSegment, ClipAsset,
    CropAspect, CropRect, DitherMode, ExportResult, MediaSource, PixelRect, PlaybackMode,
    PreviewMode, SaveState, TextStyle, TitlePosition, ToastItem, ToastKind, TrimRange, Typeface,
    MIN_CROP_PX, MIN_TRIM_GAP,
};
use crate::settings;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{Clamped, JsCast};
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    CanvasRenderingContext2d, Document, DragEvent, Element, Event, HtmlCanvasElement, HtmlElement,
    HtmlInputElement, HtmlTextAreaElement, HtmlVideoElement, ImageData, KeyboardEvent,
    PointerEvent, Url,
};

const WIDTH_PRESETS: [u32; 4] = [320, 480, 640, 960];

#[derive(Clone)]
enum ActiveDrag {
    Timeline {
        kind: TimelineDragKind,
    },
    Crop {
        handle: String,
        start_x: f64,
        start_y: f64,
        start_rect: PixelRect,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimelineDragKind {
    Start,
    End,
    Seek,
}

struct AppState {
    clips: Vec<ClipAsset>,
    selected_id: Option<String>,
    settings: AppSettings,
    save_state: SaveState,
    trims: HashMap<String, TrimRange>,
    crops: HashMap<String, CropRect>,
    results: HashMap<String, ExportResult>,
    preview_mode: PreviewMode,
    importing: bool,
    drop_depth: i32,
    job: Option<ActiveJob>,
    cancel_flag: Rc<Cell<bool>>,
    toasts: Vec<ToastItem>,
    next_id: u64,

    // Playback & stage state
    playing: bool,
    current_time: f64,
    last_tick_ms: Option<f64>,
    crop_editing: bool,
    crop_aspect: CropAspect,
    active_drag: Option<ActiveDrag>,
    mounted_stage_key: String,

    // Auto-captions (per clip, clip-time seconds)
    captions: HashMap<String, Vec<CaptionSegment>>,
    captions_rev: u64,
    captioning: Option<CaptionJob>,
    /// Per clip: actual GIF size ÷ the estimate for the same settings (from the last export).
    size_calibration: HashMap<String, f64>,
    /// Clip id -> key of its file in the persistent library (IndexedDB).
    store_keys: HashMap<String, String>,
    /// False until the saved library has been restored, so it isn't overwritten early.
    library_ready: bool,
    library_saved_json: String,
    library_saved_at: f64,
}

struct CaptionJob {
    clip_id: String,
    message: String,
    fraction: Option<f64>,
}

thread_local! {
    static CAPTIONS_PANEL_KEY: RefCell<String> = const { RefCell::new(String::new()) };
}

impl AppState {
    fn new() -> Self {
        Self {
            clips: Vec::new(),
            selected_id: None,
            settings: settings::load_settings(),
            save_state: SaveState::Idle,
            trims: HashMap::new(),
            crops: HashMap::new(),
            results: HashMap::new(),
            preview_mode: PreviewMode::Source,
            importing: false,
            drop_depth: 0,
            job: None,
            cancel_flag: Rc::new(Cell::new(false)),
            toasts: Vec::new(),
            next_id: 1,
            playing: false,
            current_time: 0.0,
            last_tick_ms: None,
            crop_editing: false,
            crop_aspect: CropAspect::Free,
            active_drag: None,
            mounted_stage_key: String::new(),
            captions: HashMap::new(),
            captions_rev: 0,
            captioning: None,
            size_calibration: HashMap::new(),
            store_keys: HashMap::new(),
            library_ready: false,
            library_saved_json: String::new(),
            library_saved_at: 0.0,
        }
    }

    fn alloc_id(&mut self, prefix: &str) -> String {
        let id = self.next_id;
        self.next_id += 1;
        format!("{prefix}-{id}")
    }

    fn selected_clip(&self) -> Option<&ClipAsset> {
        let id = self.selected_id.as_deref()?;
        self.clips.iter().find(|c| c.id == id)
    }

    fn selected_trim(&self) -> Option<TrimRange> {
        let clip = self.selected_clip()?;
        Some(
            self.trims
                .get(&clip.id)
                .copied()
                .unwrap_or(TrimRange {
                    start: 0.0,
                    end: clip.duration,
                }),
        )
    }

    fn selected_crop(&self) -> Option<CropRect> {
        let id = self.selected_id.as_deref()?;
        self.crops.get(id).copied()
    }

    fn selected_captions(&self) -> &[CaptionSegment] {
        self.selected_id
            .as_deref()
            .and_then(|id| self.captions.get(id))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn selected_result(&self) -> Option<&ExportResult> {
        let id = self.selected_id.as_deref()?;
        self.results.get(id)
    }
}

fn doc() -> Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

fn by_id(id: &str) -> Option<Element> {
    doc().get_element_by_id(id)
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn mount() -> Result<(), String> {
    let document = doc();
    let root = document
        .get_element_by_id("root")
        .ok_or_else(|| "Missing #root mount element.".to_string())?;

    root.set_inner_html(&format!(
        r#"<div class="app-shell" id="gs-shell">
  <header class="titlebar" id="gs-titlebar"></header>
  <div class="app-body">
    <aside class="sidebar" id="gs-sidebar"></aside>
    <section class="preview-pane" id="gs-preview"></section>
    <aside class="inspector" id="gs-inspector"></aside>
  </div>
  <div class="toast-stack" id="gs-toasts" aria-live="polite" aria-atomic="false"></div>
  <div class="drop-overlay is-hidden" id="gs-drop" aria-hidden="true">
    <div class="drop-card">
      <span class="drop-icon">{}</span>
      <strong>Drop to import</strong>
      <span>MP4, MOV, WebM, GIF, and other browser-supported clips</span>
    </div>
  </div>
</div>
<!-- Outside #gs-shell so their programmatic click() doesn't bubble back into the
     shell's click handler while it is still running (wasm-bindgen rejects re-entry). -->
<input id="gs-input-video" type="file" multiple accept="video/*,.mp4,.m4v,.mov,.webm,.ogv,.mkv,.avi" hidden />
<input id="gs-input-gif" type="file" multiple accept="image/gif,.gif" hidden />
<input id="gs-input-folder" type="file" multiple webkitdirectory hidden />"#,
        icons::download(28)
    ));

    let state = Rc::new(RefCell::new(AppState::new()));

    // Initial full render
    build_inspector_shell(&state.borrow());
    if let Some(open) = settings::load_open_sections() {
        for id in ["gs-sec-quality", "gs-sec-text", "gs-sec-captions", "gs-sec-advanced"] {
            if let Some(sec) = by_id(id) {
                if open.iter().any(|o| o == id) {
                    let _ = sec.set_attribute("open", "");
                } else {
                    let _ = sec.remove_attribute("open");
                }
            }
        }
    }
    render_all(&state);

    // Attach all global & delegated event listeners
    attach_listeners(state.clone());
    restore_library(state.clone());
    start_raf_loop(state);

    Ok(())
}

/// The library as it should be restored next session.
fn library_snapshot(s: &AppState) -> crate::library::LibraryState {
    use crate::library::{ClipState, LibraryState};
    let mut lib = LibraryState::default();
    for clip in &s.clips {
        let Some(key) = s.store_keys.get(&clip.id) else {
            continue;
        };
        lib.order.push(key.clone());
        lib.clips.insert(
            key.clone(),
            ClipState::new(
                s.trims.get(&clip.id).copied(),
                s.crops.get(&clip.id).copied(),
                s.captions.get(&clip.id).map(Vec::as_slice).unwrap_or(&[]),
            ),
        );
    }
    lib.selected = s.selected_id.as_ref().and_then(|id| s.store_keys.get(id)).cloned();
    lib
}

/// Writes the library record when it changed (called from the frame loop, at most once a second).
fn maybe_save_library(state: &Rc<RefCell<AppState>>, now_ms: f64) {
    let json = {
        let s = state.borrow();
        if !s.library_ready || now_ms - s.library_saved_at < 1000.0 {
            return;
        }
        library_snapshot(&s).to_json()
    };
    let mut s = state.borrow_mut();
    s.library_saved_at = now_ms;
    if json != s.library_saved_json {
        crate::library::LibraryState::save_json(&json);
        s.library_saved_json = json;
    }
}

/// Re-imports the clips saved in this browser and re-applies their edits.
fn restore_library(state: Rc<RefCell<AppState>>) {
    spawn_local(async move {
        let saved = crate::library::LibraryState::load();
        let mut rows = crate::library::load().await;
        if rows.is_empty() {
            state.borrow_mut().library_ready = true;
            return;
        }
        saved.sort(&mut rows);
        state.borrow_mut().importing = true;
        render_sidebar(&state.borrow());

        let mut restored = 0usize;
        let mut selected: Option<String> = None;
        for (key, file) in rows {
            let id = state.borrow_mut().alloc_id("clip");
            match media::import_file(file, id.clone()).await {
                Ok(clip) => {
                    let cs = saved.clips.get(&key).cloned().unwrap_or_default();
                    let mut s = state.borrow_mut();
                    let trim = cs.trim_for(clip.duration).unwrap_or(TrimRange { start: 0.0, end: clip.duration });
                    s.trims.insert(id.clone(), trim);
                    if let Some(c) = cs.crop_rect() {
                        s.crops.insert(id.clone(), c);
                    }
                    if !cs.captions.is_empty() {
                        s.captions.insert(id.clone(), cs.captions.clone());
                        s.captions_rev += 1;
                    }
                    if saved.selected.as_deref() == Some(key.as_str()) {
                        selected = Some(id.clone());
                    }
                    s.store_keys.insert(id, key);
                    s.clips.push(clip);
                    restored += 1;
                }
                // A stored file the browser can no longer read: drop it from the library.
                Err(_) => crate::library::delete(&key).await,
            }
        }

        {
            let mut s = state.borrow_mut();
            s.importing = false;
            if s.selected_id.is_none() {
                s.selected_id = selected.or_else(|| s.clips.first().map(|c| c.id.clone()));
                s.preview_mode = PreviewMode::Source;
                s.current_time = s.selected_trim().map(|t| t.start).unwrap_or(0.0);
            }
            s.library_ready = true;
        }
        render_all(&state);
        if restored > 0 {
            push_toast(
                &state,
                ToastKind::Info,
                if restored == 1 { "Restored your clip" } else { "Restored your clips" },
                Some(format!(
                    "{restored} clip{} kept in this browser from last time.",
                    if restored == 1 { "" } else { "s" }
                )),
            );
        }
    });
}

fn render_all(state: &Rc<RefCell<AppState>>) {
    render_titlebar(&state.borrow());
    render_sidebar(&state.borrow());
    sync_inspector(&state.borrow());
    render_preview_full(state);
    render_toasts(&state.borrow());
}

fn push_toast(state: &Rc<RefCell<AppState>>, kind: ToastKind, title: &str, detail: Option<String>) {
    let id = {
        let mut s = state.borrow_mut();
        let id = s.next_id;
        s.next_id += 1;
        if s.toasts.len() >= 4 {
            s.toasts.remove(0);
        }
        s.toasts.push(ToastItem {
            id,
            kind,
            title: title.to_string(),
            detail,
        });
        id
    };
    render_toasts(&state.borrow());

    let timeout_ms = match kind {
        ToastKind::Error => 6500,
        ToastKind::Success => 4800,
        ToastKind::Info => 3800,
    };
    let state_clone = state.clone();
    if let Some(win) = web_sys::window() {
        let cb = Closure::once_into_js(move || {
            let mut s = state_clone.borrow_mut();
            let before = s.toasts.len();
            s.toasts.retain(|t| t.id != id);
            if s.toasts.len() != before {
                drop(s);
                render_toasts(&state_clone.borrow());
            }
        });
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.unchecked_ref(),
            timeout_ms,
        );
    }
}

fn persist_settings(state: &Rc<RefCell<AppState>>) {
    let res = {
        let mut s = state.borrow_mut();
        s.save_state = SaveState::Saving;
        settings::save_settings(&s.settings)
    };
    {
        let mut s = state.borrow_mut();
        s.save_state = if res.is_ok() {
            SaveState::Saved
        } else {
            SaveState::Error
        };
    }
    render_titlebar(&state.borrow());

    if res.is_ok() {
        let state_clone = state.clone();
        if let Some(win) = web_sys::window() {
            let cb = Closure::once_into_js(move || {
                let mut s = state_clone.borrow_mut();
                if s.save_state == SaveState::Saved {
                    s.save_state = SaveState::Idle;
                    drop(s);
                    render_titlebar(&state_clone.borrow());
                }
            });
            let _ =
                win.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 1600);
        }
    }
}

fn render_titlebar(s: &AppState) {
    let Some(el) = by_id("gs-titlebar") else {
        return;
    };
    let context_html = if let Some(clip) = s.selected_clip() {
        format!(
            r#"<span class="titlebar-file">{}</span>
               <span class="titlebar-meta">{} · {}</span>"#,
            escape_html(&clip.file_name),
            format_dimensions(clip.width, clip.height),
            escape_html(&clip.extension)
        )
    } else {
        r#"<span class="titlebar-file is-muted">No clip selected</span>"#.to_string()
    };

    let save_html = match s.save_state {
        SaveState::Idle => String::new(),
        SaveState::Saving => format!(
            r#"<span class="save-indicator">{} Saving</span>"#,
            icons::loader_spin(12)
        ),
        SaveState::Saved => format!(
            r#"<span class="save-indicator">{} Saved</span>"#,
            icons::check(12)
        ),
        SaveState::Error => format!(
            r#"<span class="save-indicator is-error">{} Not saved</span>"#,
            icons::alert_circle(12)
        ),
    };

    el.set_inner_html(&format!(
        r#"<div class="titlebar-brand">
  {}
  <span class="brand-name">Gifsmith</span>
</div>
<span class="titlebar-divider"></span>
<div class="titlebar-context">{context_html}</div>
<div class="titlebar-spacer"></div>
{save_html}"#,
        icons::brand_mark(22)
    ));
}

fn render_sidebar(s: &AppState) {
    let Some(el) = by_id("gs-sidebar") else {
        return;
    };
    let disabled = if s.importing || s.job.is_some() {
        " disabled"
    } else {
        ""
    };

    let list_html = if s.clips.is_empty() && !s.importing {
        format!(
            r#"<div class="library-empty">
  <div class="library-empty-mark">{}</div>
  <p>No clips yet</p>
  <span>Drop a video or GIF in, or add one with the buttons above.</span>
</div>"#,
            icons::film(22)
        )
    } else {
        let mut items = String::new();
        if s.importing {
            items.push_str(&format!(
                r#"<div class="importing-row">{}<span>Reading your files…</span></div>"#,
                icons::loader_spin(14)
            ));
        }
        for clip in &s.clips {
            let selected = s.selected_id.as_deref() == Some(&clip.id);
            let sel_cls = if selected { " is-selected" } else { "" };
            let thumb_html = match &clip.thumbnail {
                Some(src) => format!(r#"<img src="{}" alt="" draggable="false" />"#, escape_html(src)),
                None => icons::film(18),
            };
            items.push_str(&format!(
                r#"<div class="video-item{sel_cls}">
  <button type="button" class="video-select" data-action="select-clip" data-value="{id}" title="{name}">
    <span class="video-thumb">
      {thumb_html}
      <span class="video-duration">{dur}</span>
    </span>
    <span class="video-copy">
      <span class="video-name">{name}</span>
      <span class="video-meta">{dims}<span class="meta-dot"></span>{codec}</span>
    </span>
  </button>
  <button type="button" class="video-remove" data-action="remove-clip" data-value="{id}" aria-label="Remove {name}" title="Remove from library">
    {trash}
  </button>
</div>"#,
                id = escape_html(&clip.id),
                name = escape_html(&clip.file_name),
                dur = format_duration(clip.duration, false),
                dims = format_dimensions(clip.width, clip.height),
                codec = escape_html(&clip.codec),
                trash = icons::trash(13),
            ));
        }
        items
    };

    el.set_inner_html(&format!(
        r#"<div class="sidebar-top">
  <div class="library-heading">
    <div class="library-title">
      <span>Library</span>
      <span class="count-badge">{count}</span>
    </div>
    <div class="library-actions">
      <button type="button" class="icon-button" data-action="import-videos"{disabled} aria-label="Import video files" title="Import videos (⌘O)">{plus}</button>
      <button type="button" class="icon-button" data-action="import-gifs"{disabled} aria-label="Import a GIF to edit" title="Import a GIF to edit (⇧⌘G)">{file_img}</button>
      <button type="button" class="icon-button" data-action="import-folder"{disabled} aria-label="Import a folder" title="Import a folder (⇧⌘O)">{folder}</button>
    </div>
  </div>
  <p class="library-subtitle">Kept in this browser between visits. Never uploaded.</p>
</div>
<div class="video-list">{list_html}</div>
<div class="sidebar-footer">
  <div class="tool-status is-ready" title="Pure Rust GIF encoder compiled to WebAssembly">
    <span class="status-dot"></span>
    <span>Encoder ready</span>
  </div>
  <span class="drop-hint">Drop videos or GIFs anywhere</span>
</div>"#,
        count = s.clips.len(),
        plus = icons::plus(15),
        file_img = icons::file_image(15),
        folder = icons::folder_plus(15),
    ));
}

fn build_inspector_shell(s: &AppState) {
    let Some(el) = by_id("gs-inspector") else {
        return;
    };
    let width_val = if s.settings.width == 0 {
        String::new()
    } else {
        s.settings.width.to_string()
    };

    let mut presets_html = String::from(
        r#"<button type="button" class="preset" data-action="set-width" data-value="0">Source</button>"#,
    );
    for p in WIDTH_PRESETS {
        presets_html.push_str(&format!(
            r#"<button type="button" class="preset" data-action="set-width" data-value="{p}">{p}</button>"#
        ));
    }
    let chevron = icons::chevron_down(14);
    let text_open = if s.settings.title_text.trim().is_empty() && s.settings.credit_text.trim().is_empty() {
        ""
    } else {
        " open"
    };

    el.set_inner_html(&format!(
        r#"<div class="inspector-scroll">
  <details class="panel-section" id="gs-sec-quality" open>
    <summary class="panel-summary"><span class="panel-title">Quality</span><span class="panel-hint" id="gs-quality-hint"></span>{chevron}</summary>
    <div class="panel-body">
      <div class="segmented quality-presets" role="radiogroup" aria-label="Quality preset" id="gs-seg-quality">
        <button type="button" role="radio" class="segment" data-action="set-quality" data-value="small" title="320 px · 10 fps · 64 colors"><span>Small</span></button>
        <button type="button" role="radio" class="segment" data-action="set-quality" data-value="balanced" title="640 px · 15 fps · 160 colors"><span>Balanced</span></button>
        <button type="button" role="radio" class="segment" data-action="set-quality" data-value="high" title="960 px · 24 fps · 256 colors"><span>High</span></button>
        <button type="button" role="radio" class="segment" data-action="set-quality" data-value="custom" title="Your own mix. Fine-tune it under Advanced."><span>Custom</span></button>
      </div>

      <div class="field width-field">
        <div class="slider-heading">
          <label class="field-label" for="gs-in-width">Width</label>
          <div class="number-input">
            <input id="gs-in-width" type="number" min="0" max="1600" step="10" inputmode="numeric" placeholder="Auto" value="{width_val}" />
            <span>px</span>
          </div>
        </div>
        <div class="preset-row" id="gs-width-presets">{presets_html}</div>
        <span class="field-help" id="gs-width-help">Height follows the source aspect ratio.</span>
      </div>

      <div class="slider-field">
        <div class="slider-heading">
          <label class="field-label" for="gs-in-fps">Frame rate</label>
          <span class="value-pill" id="gs-val-fps">{fps} fps</span>
        </div>
        <input id="gs-in-fps" type="range" class="range-input" min="5" max="30" step="1" value="{fps}" aria-label="Frame rate" />
        <span class="field-help" id="gs-help-fps">Higher is smoother; lower is lighter.</span>
      </div>
    </div>
  </details>

  <details class="panel-section" id="gs-sec-text"{text_open}>
    <summary class="panel-summary"><span class="panel-title">Text</span><span class="panel-hint" id="gs-text-hint"></span>{chevron}</summary>
    <div class="panel-body">
      <div class="field">
        <div class="slider-heading">
          <label class="field-label" for="gs-in-title">Title</label>
          <span class="char-count" id="gs-cnt-title">0/160</span>
        </div>
        <textarea id="gs-in-title" class="text-input text-area" rows="2" maxlength="160" placeholder="A line worth putting on it">{title}</textarea>
      </div>

      <div class="field">
        <div class="slider-heading">
          <label class="field-label" for="gs-in-credit">Credit</label>
          <span class="char-count" id="gs-cnt-credit">0/160</span>
        </div>
        <input id="gs-in-credit" type="text" class="text-input" maxlength="160" placeholder="Film by…" value="{credit}" />
      </div>

      <div class="field">
        <span class="field-label">Placement</span>
        <div class="segmented segmented--compact" role="radiogroup" aria-label="Title placement" id="gs-seg-pos">
          <button type="button" role="radio" class="segment" data-action="set-title-pos" data-value="top"><span>Title on top</span></button>
          <button type="button" role="radio" class="segment" data-action="set-title-pos" data-value="bottom"><span>Title below</span></button>
        </div>
      </div>

      <div class="two-up">
        <div class="field">
          <span class="field-label">Typeface</span>
          <div class="segmented segmented--compact" role="radiogroup" aria-label="Typeface" id="gs-seg-typeface">
            <button type="button" role="radio" class="segment" data-action="set-typeface" data-value="sans"><span>Sans</span></button>
            <button type="button" role="radio" class="segment" data-action="set-typeface" data-value="serif"><span>Serif</span></button>
          </div>
        </div>
        <div class="field">
          <span class="field-label">Backdrop</span>
          <div class="segmented segmented--compact" role="radiogroup" aria-label="Text backdrop" id="gs-seg-style">
            <button type="button" role="radio" class="segment" data-action="set-text-style" data-value="shadow" title="A soft drop shadow behind the letters"><span>Shadow</span></button>
            <button type="button" role="radio" class="segment" data-action="set-text-style" data-value="scrim" title="A dark gradient fading in behind the text"><span>Gradient</span></button>
          </div>
        </div>
      </div>

      <div class="slider-field">
        <div class="slider-heading">
          <label class="field-label" for="gs-in-textscale">Text size</label>
          <span class="value-pill" id="gs-val-textscale">{text_scale}%</span>
        </div>
        <input id="gs-in-textscale" type="range" class="range-input" min="50" max="160" step="5" value="{text_scale}" aria-label="Text size" />
      </div>
    </div>
  </details>

  <details class="panel-section" id="gs-sec-captions">
    <summary class="panel-summary"><span class="panel-title">Captions</span><span class="panel-hint" id="gs-captions-hint"></span>{chevron}</summary>
    <div class="panel-body">
      <div id="gs-captions-body"></div>
      <div id="gs-captions-options">
        <div class="two-up">
          <div class="field">
            <span class="field-label">Model</span>
            <div class="segmented segmented--compact" role="radiogroup" aria-label="Caption model" id="gs-seg-capmodel">
              <button type="button" role="radio" class="segment" data-action="set-caption-model" data-value="tiny" title="Whisper Tiny: quicker download and transcription"><span>Fast</span></button>
              <button type="button" role="radio" class="segment" data-action="set-caption-model" data-value="base" title="Whisper Base: better with accents and noise, larger download"><span>Accurate</span></button>
            </div>
          </div>
          <div class="field">
            <label class="field-label" for="gs-in-caplang">Language</label>
            <select id="gs-in-caplang" class="text-input select-input">{lang_options}</select>
          </div>
        </div>
        <p class="type-footnote">Speech is transcribed on this device; audio is never uploaded. The first run downloads the Whisper model once from Hugging Face.</p>
      </div>
    </div>
  </details>

  <details class="panel-section" id="gs-sec-advanced">
    <summary class="panel-summary"><span class="panel-title">Advanced</span><span class="panel-hint" id="gs-advanced-hint"></span>{chevron}</summary>
    <div class="panel-body">
      <div class="slider-field">
        <div class="slider-heading">
          <label class="field-label" for="gs-in-colors">Colors</label>
          <span class="value-pill" id="gs-val-colors">{colors}</span>
        </div>
        <input id="gs-in-colors" type="range" class="range-input" min="8" max="256" step="8" value="{colors}" aria-label="Colors" />
        <span class="field-help" id="gs-help-colors">Fewer colors = smaller file.</span>
      </div>

      <div class="field">
        <span class="field-label">Color blending</span>
        <div class="segmented segmented--compact" role="radiogroup" aria-label="Color blending (dithering)" id="gs-seg-dither">
          <button type="button" role="radio" class="segment" data-action="set-dither" data-value="sierra" title="Sierra Lite error-diffusion dithering"><span>Smooth</span></button>
          <button type="button" role="radio" class="segment" data-action="set-dither" data-value="bayer" title="Bayer 4×4 ordered dithering"><span>Patterned</span></button>
          <button type="button" role="radio" class="segment" data-action="set-dither" data-value="none" title="No dithering"><span>Off</span></button>
        </div>
        <span class="field-help" id="gs-help-dither"></span>
      </div>

      <div class="switch-row">
        <div class="switch-copy">
          <span class="field-label">Only store changed pixels</span>
          <span class="field-help">Frame-diff optimisation. Much smaller files for most clips.</span>
        </div>
        <button type="button" role="switch" class="switch" id="gs-sw-optimize" data-action="toggle-optimize" aria-label="Only store changed pixels"><span class="switch-knob"></span></button>
      </div>
    </div>
  </details>

  <div class="inspector-end" aria-hidden="true"></div>
</div>

<div class="export-panel" id="gs-export-panel"></div>"#,
        fps = s.settings.fps,
        colors = s.settings.colors,
        title = escape_html(&s.settings.title_text),
        credit = escape_html(&s.settings.credit_text),
        text_scale = s.settings.text_scale,
        lang_options = CAPTION_LANGUAGES
            .iter()
            .map(|(code, name)| format!(
                r#"<option value="{code}"{}>{name}</option>"#,
                if *code == s.settings.caption_language { " selected" } else { "" }
            ))
            .collect::<String>(),
    ));
}

fn sync_segmented(container_id: &str, active_value: &str) {
    let Some(container) = by_id(container_id) else {
        return;
    };
    let Ok(buttons) = container.query_selector_all("button.segment") else {
        return;
    };
    for i in 0..buttons.length() {
        if let Some(node) = buttons.item(i) {
            if let Ok(btn) = node.dyn_into::<Element>() {
                let val = btn.get_attribute("data-value").unwrap_or_default();
                let active = val == active_value;
                let _ = btn.class_list().toggle_with_force("is-active", active);
                let _ = btn.set_attribute("aria-checked", if active { "true" } else { "false" });
            }
        }
    }
}

fn sync_slider_progress(input_id: &str, value: f64, min: f64, max: f64) {
    if let Some(el) = by_id(input_id) {
        if let Ok(html_el) = el.dyn_into::<HtmlElement>() {
            let pct = ((value - min) / (max - min) * 100.0).clamp(0.0, 100.0);
            let _ = html_el
                .style()
                .set_property("--range-progress", &format!("{pct:.2}%"));
        }
    }
}

fn set_text(id: &str, text: &str) {
    if let Some(el) = by_id(id) {
        el.set_text_content(Some(text));
    }
}

fn format_caption_time(t: f64) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0).floor() as u32, t % 60.0)
}

/// Rebuilds the captions panel when its inputs change (not on every keystroke).
fn render_captions_panel(s: &AppState) {
    let Some(body) = by_id("gs-captions-body") else {
        return;
    };
    let clip = s.selected_clip();
    let segs = s.selected_captions();
    let job_here = s
        .captioning
        .as_ref()
        .filter(|j| Some(j.clip_id.as_str()) == s.selected_id.as_deref());
    let key = format!(
        "{:?}|{}|{}|{:?}|{}|{}|{}",
        clip.map(|c| &c.id),
        s.captions_rev,
        segs.len(),
        job_here.map(|j| (&j.message, j.fraction.map(|f| (f * 100.0) as u32))),
        s.captioning.is_some(),
        s.job.is_some(),
        s.settings.burn_captions
    );
    let changed = CAPTIONS_PANEL_KEY.with(|k| {
        let mut k = k.borrow_mut();
        if *k == key {
            false
        } else {
            *k = key;
            true
        }
    });
    if !changed {
        return;
    }

    let Some(clip) = clip else {
        body.set_inner_html(r#"<p class="field-help">Import a video to caption its speech.</p>"#);
        return;
    };
    if !matches!(clip.source, MediaSource::Video { .. }) {
        body.set_inner_html(r#"<p class="field-help caption-unavailable">GIFs have no audio, so there’s nothing to caption. Captions work with video clips.</p>"#);
        return;
    }

    if let Some(job) = job_here {
        let bar = match job.fraction {
            Some(f) => format!(r#"<div class="job-progress"><span style="width:{:.1}%"></span></div>"#, f * 100.0),
            None => r#"<div class="job-progress is-indeterminate"><span></span></div>"#.to_string(),
        };
        body.set_inner_html(&format!(
            r#"<div class="caption-status"><span class="job-spinner">{}</span><span>{}</span></div>{bar}"#,
            icons::loader_spin(14),
            escape_html(&job.message)
        ));
        return;
    }

    let busy = s.captioning.is_some() || s.job.is_some();
    let disabled = if busy { " disabled" } else { "" };
    let mut html = String::new();
    if segs.is_empty() {
        html.push_str(&format!(
            r#"<button type="button" class="button button-primary caption-generate" data-action="generate-captions"{disabled}>{} Generate captions</button>
<p class="field-help caption-explainer">Transcribes the speech in the trimmed selection, then lets you edit each line. The first run downloads the Whisper model, so it takes a little longer.</p>"#,
            icons::captions(15)
        ));
    } else {
        html.push_str(&format!(
            r#"<div class="caption-actions"><button type="button" class="button button-quiet button-small" data-action="generate-captions"{disabled}>{} Regenerate</button><button type="button" class="text-button" data-action="clear-captions"{disabled}>{} Clear</button></div>"#,
            icons::captions(14),
            icons::x_mark(12)
        ));
    }
    if segs.is_empty() {
    } else {
        let on = s.settings.burn_captions;
        html.push_str(&format!(
            r#"<div class="switch-row"><div class="switch-copy"><span class="field-label">Burn into GIF</span><span class="field-help">Shown at the bottom, or the top when a credit sits below.</span></div><button type="button" role="switch" class="switch{}" aria-checked="{}" data-action="toggle-burn-captions" aria-label="Burn captions into the GIF"><span class="switch-knob"></span></button></div>"#,
            if on { " is-on" } else { "" },
            on
        ));
        html.push_str(r#"<div class="caption-list">"#);
        for (i, seg) in segs.iter().enumerate() {
            html.push_str(&format!(
                r#"<div class="caption-row"><button type="button" class="caption-time" data-action="seek-caption" data-value="{:.3}" title="Jump to this caption">{}</button><input id="gs-cap-{i}" type="text" class="text-input caption-input" maxlength="200" value="{}" aria-label="Caption {}" /></div>"#,
                seg.start,
                format_caption_time(seg.start),
                escape_html(&seg.text),
                i + 1
            ));
        }
        html.push_str("</div>");
    }
    body.set_inner_html(&html);
}

/// Shows the caption under the playhead on the stage, mirroring the export.
fn sync_caption_live(s: &AppState) {
    let Some(el) = by_id("gs-caption-live") else {
        return;
    };
    let text = if s.settings.burn_captions && s.preview_mode != PreviewMode::Result {
        caption_at(s.selected_captions(), s.current_time).map(|(_, c)| c.text.trim().to_string())
    } else {
        None
    };
    let current = el.get_attribute("data-text").unwrap_or_default();
    let next = text.clone().unwrap_or_default();
    if current != next {
        let _ = el.set_attribute("data-text", &next);
        if let Some(span) = el.first_element_child() {
            span.set_text_content(Some(&next));
        }
        let _ = el.class_list().toggle_with_force("is-hidden", text.is_none());
    }
}

fn start_captioning(state: Rc<RefCell<AppState>>) {
    let (clip_id, url, start, end, model, language) = {
        let mut s = state.borrow_mut();
        if s.captioning.is_some() || s.job.is_some() {
            return;
        }
        let Some(clip) = s.selected_clip().cloned() else {
            return;
        };
        let MediaSource::Video { object_url } = &clip.source else {
            return;
        };
        let trim = s.selected_trim().unwrap_or(TrimRange { start: 0.0, end: clip.duration });
        s.captioning = Some(CaptionJob {
            clip_id: clip.id.clone(),
            message: "Reading audio…".to_string(),
            fraction: None,
        });
        (
            clip.id.clone(),
            object_url.clone(),
            trim.start,
            trim.end,
            s.settings.caption_model,
            s.settings.caption_language.clone(),
        )
    };
    render_all(&state);

    spawn_local(async move {
        let st = state.clone();
        let progress = Closure::<dyn FnMut(String, f64, String)>::new(move |stage: String, frac: f64, detail: String| {
            let message = match stage.as_str() {
                "audio" => "Reading audio…".to_string(),
                "download" if !detail.is_empty() => format!("Downloading the Whisper model ({detail})…"),
                "download" => "Downloading the Whisper model…".to_string(),
                "transcribe" if detail == "webgpu" => "Transcribing on the GPU…".to_string(),
                "transcribe" => "Transcribing…".to_string(),
                _ => "Working…".to_string(),
            };
            {
                let mut s = st.borrow_mut();
                if let Some(job) = s.captioning.as_mut() {
                    job.message = message;
                    job.fraction = (frac >= 0.0).then_some(frac.min(1.0));
                }
            }
            render_captions_panel(&st.borrow());
        });
        let res = crate::engine::transcribe(&url, start, end, model, &language, &progress).await;
        drop(progress);
        state.borrow_mut().captioning = None;
        match res {
            Ok(segs) if segs.is_empty() => {
                push_toast(&state, ToastKind::Info, "No speech found", Some("Whisper didn’t hear any words in this selection.".to_string()));
            }
            Ok(segs) => {
                let n = segs.len();
                {
                    let mut s = state.borrow_mut();
                    s.captions.insert(clip_id, segs);
                    s.captions_rev += 1;
                    if s.preview_mode == PreviewMode::Result {
                        s.preview_mode = PreviewMode::Source;
                    }
                }
                push_toast(
                    &state,
                    ToastKind::Success,
                    "Captions ready",
                    Some(format!("{n} caption{}. Edit them in the inspector.", if n == 1 { "" } else { "s" })),
                );
            }
            Err(err) => {
                push_toast(&state, ToastKind::Error, "Couldn’t create captions", Some(err));
            }
        }
        render_all(&state);
    });
}

fn set_hint(id: &str, text: &str) {
    set_text(id, text);
}

fn sync_switch(id: &str, on: bool) {
    if let Some(sw) = by_id(id) {
        let _ = sw.class_list().toggle_with_force("is-on", on);
        let _ = sw.set_attribute("aria-checked", if on { "true" } else { "false" });
    }
}

fn sync_inspector(s: &AppState) {
    sync_segmented("gs-seg-capmodel", s.settings.caption_model.as_str());
    render_captions_panel(s);
    let clip = s.selected_clip();
    let trim = s.selected_trim();
    let crop = s.selected_crop();
    let cropped = crop.map(|c| c.is_active()).unwrap_or(false);

    // Quality preset
    let preset = QualityPreset::detect(&s.settings);
    sync_segmented("gs-seg-quality", preset.as_str());

    // Width: show what will actually be exported, and why when it's capped.
    let source_w = clip
        .map(|c| cropped_source_size(c.width, c.height, crop).0)
        .unwrap_or(0);
    let out_dims = clip.map(|c| output_dimensions(c.width, c.height, &s.settings, crop));
    let effective_w = out_dims.map(|(w, _)| w);
    let capped = matches!(effective_w, Some(w) if s.settings.width > w);
    if let Some(inp) = by_id("gs-in-width").and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
        let focused = doc()
            .active_element()
            .map(|a| a.id() == "gs-in-width")
            .unwrap_or(false);
        if !focused {
            let shown = match (effective_w, s.settings.width) {
                (Some(w), _) => w.to_string(),
                (None, 0) => String::new(),
                (None, w) => w.to_string(),
            };
            if inp.value() != shown {
                inp.set_value(&shown);
            }
        }
    }
    if let Some(container) = by_id("gs-width-presets") {
        if let Ok(buttons) = container.query_selector_all("button.preset") {
            for i in 0..buttons.length() {
                if let Some(node) = buttons.item(i) {
                    if let Ok(btn) = node.dyn_into::<web_sys::HtmlButtonElement>() {
                        let val: u32 = btn
                            .get_attribute("data-value")
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0);
                        let active = match effective_w {
                            Some(w) if val == 0 => w == source_w,
                            Some(w) => w == val && !(val == source_w && s.settings.width == 0),
                            None => s.settings.width == val,
                        };
                        let too_big = val > 0 && source_w > 0 && val > source_w;
                        let _ = btn.class_list().toggle_with_force("is-active", active);
                        btn.set_disabled(too_big);
                        if too_big {
                            let _ = btn.set_attribute(
                                "title",
                                &format!("Larger than the source ({source_w} px). GIFs aren’t upscaled."),
                            );
                        } else if val == 0 && source_w > 0 {
                            let _ = btn.set_attribute("title", &format!("Full source width ({source_w} px)"));
                        } else {
                            let _ = btn.remove_attribute("title");
                        }
                    }
                }
            }
        }
    }
    set_text(
        "gs-width-help",
        &match out_dims {
            Some((w, h)) if capped => format!(
                "Capped at {w} px, the {} width. GIFs aren’t upscaled. Height {h} px.",
                if cropped { "cropped" } else { "source" }
            ),
            Some((_, h)) => format!(
                "Height {h} px, following the {} aspect ratio.",
                if cropped { "cropped" } else { "source" }
            ),
            None => "Height follows the source aspect ratio.".to_string(),
        },
    );

    // FPS
    set_text("gs-val-fps", &format!("{} fps", s.settings.fps));
    sync_slider_progress("gs-in-fps", s.settings.fps as f64, 5.0, 30.0);
    set_text(
        "gs-help-fps",
        if s.settings.fps >= 24 {
            "Silky motion, larger file."
        } else if s.settings.fps <= 10 {
            "Choppier motion, much smaller file."
        } else {
            "Higher is smoother; lower is smaller."
        },
    );

    // Advanced
    set_text("gs-val-colors", &s.settings.colors.to_string());
    sync_slider_progress("gs-in-colors", s.settings.colors as f64, 8.0, 256.0);
    set_text(
        "gs-help-colors",
        if s.settings.colors <= 64 {
            "Fewer colors = smaller file. Gradients may band."
        } else if s.settings.colors >= 200 {
            "More colors = richer gradients, larger file."
        } else {
            "Fewer colors = smaller file."
        },
    );
    sync_segmented("gs-seg-dither", s.settings.dither.as_str());
    set_text(
        "gs-help-dither",
        match s.settings.dither {
            DitherMode::Sierra => "Blends colors with fine noise. Best for video.",
            DitherMode::Bayer => "Blends with a regular grid pattern. Smaller files.",
            DitherMode::None => "Crisp flat colors. Gradients may show bands.",
        },
    );
    sync_switch("gs-sw-optimize", s.settings.optimize);
    let dither_label = match s.settings.dither {
        DitherMode::Sierra => "Smooth",
        DitherMode::Bayer => "Patterned",
        DitherMode::None => "No blending",
    };
    set_hint("gs-advanced-hint", &format!("{} colors · {dither_label}", s.settings.colors));
    set_hint(
        "gs-quality-hint",
        match preset {
            QualityPreset::Small => "Small",
            QualityPreset::Balanced => "Balanced",
            QualityPreset::High => "High",
            QualityPreset::Custom => "Custom",
        },
    );

    // Text
    set_text("gs-cnt-title", &format!("{}/160", s.settings.title_text.chars().count()));
    set_text("gs-cnt-credit", &format!("{}/160", s.settings.credit_text.chars().count()));
    sync_segmented("gs-seg-pos", s.settings.title_position.as_str());
    sync_segmented("gs-seg-typeface", s.settings.typeface.as_str());
    sync_segmented("gs-seg-style", s.settings.text_style.as_str());
    set_text("gs-val-textscale", &format!("{}%", s.settings.text_scale));
    sync_slider_progress("gs-in-textscale", s.settings.text_scale as f64, 50.0, 160.0);
    let title = s.settings.title_text.trim();
    let credit = s.settings.credit_text.trim();
    set_hint(
        "gs-text-hint",
        &if !title.is_empty() {
            let t: String = title.chars().take(22).collect();
            if title.chars().count() > 22 { format!("{t}…") } else { t }
        } else if !credit.is_empty() {
            "Credit only".to_string()
        } else {
            "None".to_string()
        },
    );

    // Captions: only meaningful for video clips.
    let is_video = matches!(clip.map(|c| &c.source), Some(MediaSource::Video { .. }));
    if let Some(opts) = by_id("gs-captions-options") {
        let _ = opts.class_list().toggle_with_force("is-hidden", !is_video);
    }
    if let Some(sec) = by_id("gs-sec-captions") {
        let _ = sec.class_list().toggle_with_force("is-unavailable", clip.is_some() && !is_video);
    }
    let n_caps = s.selected_captions().len();
    set_hint(
        "gs-captions-hint",
        &if clip.is_some() && !is_video {
            "Video only".to_string()
        } else if s.captioning.is_some() {
            "Working…".to_string()
        } else if n_caps > 0 {
            format!("{n_caps} line{}", if n_caps == 1 { "" } else { "s" })
        } else {
            "Off".to_string()
        },
    );

    // Export footer: the single place output stats are shown.
    let out_dur = trim
        .map(|t| output_duration(t, s.settings.playback))
        .unwrap_or(0.0);
    let frame_count = if out_dur > 0.0 {
        (out_dur * s.settings.fps as f64).round().max(1.0) as u32
    } else {
        0
    };
    sync_export_panel(s, out_dims, frame_count, out_dur);
}

fn sync_export_panel(s: &AppState, out_dims: Option<(u32, u32)>, frame_count: u32, out_dur: f64) {
    let Some(panel) = by_id("gs-export-panel") else {
        return;
    };
    let clip = s.selected_clip();
    let can_export = clip.is_some() && s.job.is_none();

    if let Some(job) = &s.job {
        let indet = job.percent.is_none();
        let indet_cls = if indet { " is-indeterminate" } else { "" };
        let bar_style = job
            .percent
            .map(|p| format!(r#" style="width:{p:.1}%""#))
            .unwrap_or_default();
        let cancel_disabled = if job.cancelling { " disabled" } else { "" };
        let cancel_icon = if job.cancelling {
            icons::loader_spin(16)
        } else {
            icons::x_mark(16)
        };
        let cancel_label = if job.cancelling {
            "Cancelling…"
        } else {
            "Cancel export"
        };
        panel.set_inner_html(&format!(
            r#"<div class="export-progress">
  <div class="export-progress-bar{indet_cls}"><span{bar_style}></span></div>
  <span>{}</span>
</div>
<button type="button" class="export-button is-cancel" data-action="cancel-export"{cancel_disabled}>
  {cancel_icon}
  {cancel_label}
</button>"#,
            escape_html(&job.message)
        ));
        return;
    }

    let summary_html = match (clip, out_dims) {
        (Some(c), Some((w, h))) => {
            let cal = s.size_calibration.get(&c.id).copied().unwrap_or(1.0);
            let bytes = estimate_gif_bytes(w, h, frame_count, &s.settings, cal);
            let calibrated = s.size_calibration.contains_key(&c.id);
            let warn = exceeded_limit(bytes)
                .map(|limit| {
                    format!(
                        r#"<div class="size-warning" role="status">{} Over {limit}. Try the Small preset, a lower frame rate or a shorter trim.</div>"#,
                        icons::alert_triangle(13)
                    )
                })
                .unwrap_or_default();
            format!(
                r#"{warn}<div class="export-estimate"><div class="estimate-line"><span class="estimate-size{}" title="{}">~{}</span><span class="estimate-label">estimated size</span></div><span class="estimate-meta">{} · {} fps · {} · {} frames</span></div>"#,
                if exceeded_limit(bytes).is_some() { " is-over" } else { "" },
                if calibrated {
                    "Estimated from this clip’s last export"
                } else {
                    "Rough estimate. It gets more accurate after the first export."
                },
                format_bytes(bytes),
                format_dimensions(w, h),
                s.settings.fps,
                format_duration(out_dur, true),
                frame_count
            )
        }
        _ => r#"<div class="export-estimate"><span class="estimate-meta">Bring in a clip to get started.</span></div>"#.to_string(),
    };
    let disabled = if can_export { "" } else { " disabled" };
    panel.set_inner_html(&format!(
        r#"{summary_html}
<button type="button" class="export-button" data-action="export-gif"{disabled} title="Export a GIF (⌘⏎)">
  {}
  <span>Export GIF</span>
  <kbd>⌘⏎</kbd>
</button>"#,
        icons::download(16)
    ));
}

fn render_toasts(s: &AppState) {
    let Some(el) = by_id("gs-toasts") else {
        return;
    };
    if s.toasts.is_empty() {
        el.set_inner_html("");
        return;
    }
    let mut html = String::new();
    for toast in &s.toasts {
        let icon = match toast.kind {
            ToastKind::Success => icons::check_circle(17),
            ToastKind::Error => icons::alert_circle(17),
            ToastKind::Info => icons::info(17),
        };
        let detail = toast
            .detail
            .as_deref()
            .map(|d| format!("<p>{}</p>", escape_html(d)))
            .unwrap_or_default();
        html.push_str(&format!(
            r#"<div class="toast {}" role="status">
  <span class="toast-icon">{icon}</span>
  <div class="toast-copy"><strong>{}</strong>{detail}</div>
  <button type="button" class="toast-close" data-action="dismiss-toast" data-value="{}" aria-label="Dismiss notification">{}</button>
</div>"#,
            toast.kind.class_name(),
            escape_html(&toast.title),
            toast.id,
            icons::x_mark(13),
        ));
    }
    el.set_inner_html(&html);
}

fn compute_frame_fit(stage_w: f64, stage_h: f64, aspect: f64) -> (u32, u32) {
    if stage_w <= 0.0 || stage_h <= 0.0 {
        return (0, 0);
    }
    let mut w = stage_w;
    let mut h = w / aspect.max(0.01);
    if h > stage_h {
        h = stage_h;
        w = h * aspect;
    }
    (w.floor() as u32, h.floor() as u32)
}

fn render_preview_full(state: &Rc<RefCell<AppState>>) {
    let Some(pane) = by_id("gs-preview") else {
        return;
    };

    let s = state.borrow();
    let clip = s.selected_clip();
    let result = s.selected_result();
    let show_result = s.preview_mode == PreviewMode::Result && result.is_some();
    let crop = s.selected_crop();
    let crop_active = crop.map(|c| c.is_active()).unwrap_or(false);
    let editing_crop = s.crop_editing && clip.is_some() && !show_result && s.job.is_none();

    // Preview header
    let heading_html = if result.is_some() {
        let src_active = if !show_result { " is-active" } else { "" };
        let res_active = if show_result { " is-active" } else { "" };
        let res_disabled = if s.job.is_some() { " disabled" } else { "" };
        format!(
            r#"<div class="preview-tabs" role="tablist" aria-label="Preview mode">
  <button type="button" role="tab" aria-selected="{}" class="preview-tab{src_active}" data-action="set-preview-mode" data-value="source">Source</button>
  <button type="button" role="tab" aria-selected="{}" class="preview-tab{res_active}" data-action="set-preview-mode" data-value="result"{res_disabled}>GIF<span class="tab-dot"></span></button>
</div>"#,
            !show_result, show_result
        )
    } else {
        r#"<span class="preview-label">Preview</span>"#.to_string()
    };

    // Playback direction + loop live next to the preview they affect. Output stats are shown
    // once, in the export footer.
    let head_meta_html = if clip.is_some() && !show_result {
        let pb = s.settings.playback;
        let btn = |mode: PlaybackMode, icon: String, label: &str, tip: &str| {
            let on = pb == mode;
            format!(
                r#"<button type="button" role="radio" aria-checked="{on}" class="pb-btn{}" data-action="set-playback" data-value="{}" title="{tip}" aria-label="{label}">{icon}<span>{label}</span></button>"#,
                if on { " is-active" } else { "" },
                mode.as_str()
            )
        };
        let loop_on = s.settings.loop_forever;
        format!(
            r#"<div class="preview-head-meta">
  <div class="pb-control" role="radiogroup" aria-label="Playback direction">{}{}{}</div>
  <button type="button" class="pb-loop{}" data-action="toggle-loop" aria-pressed="{loop_on}" title="{}" aria-label="Loop forever">{}<span>Loop</span></button>
</div>"#,
            btn(PlaybackMode::Forward, icons::arrow_right(13), "Forward", "Play the selection in its original direction"),
            btn(PlaybackMode::Reverse, icons::arrow_left(13), "Reverse", "Play the selection backwards"),
            btn(PlaybackMode::Boomerang, icons::repeat2(13), "Boomerang", "Forward, then back. Doubles the GIF’s length."),
            if loop_on { " is-on" } else { "" },
            if loop_on { "Loops forever. Click to play once." } else { "Plays once. Click to loop forever." },
            icons::infinity(14)
        )
    } else {
        String::new()
    };

    if clip.is_none() {
        let disabled = if s.importing { " disabled" } else { "" };
        let import_btn_icon = if s.importing {
            icons::loader_spin(15)
        } else {
            icons::plus(15)
        };
        let import_btn_label = if s.importing {
            "Importing…"
        } else {
            "Import videos"
        };
        pane.set_inner_html(&format!(
            r#"<div class="preview-head"><div class="preview-heading">{heading_html}</div></div>
<div class="stage is-empty" id="gs-stage">
  <div class="empty-stage">
    <div class="empty-art" aria-hidden="true">{brand}</div>
    <h1 class="empty-title">Turn video into GIFs</h1>
    <p class="empty-description">Drop a clip anywhere to start. Trim, crop, caption, and export an optimized GIF. Files never leave your browser.</p>
    <div class="empty-actions">
      <button type="button" class="button button-primary" data-action="import-videos"{disabled}>{import_btn_icon} {import_btn_label}</button>
      <button type="button" class="button button-quiet" data-action="import-gifs"{disabled}>{file_img} Import a GIF</button>
      <button type="button" class="button button-quiet" data-action="import-folder"{disabled}>{folder} Choose a folder</button>
      <button type="button" class="button button-quiet" data-action="load-demo"{disabled}>{play} Try a sample clip</button>
    </div>
    <p class="empty-formats">MP4 · MOV · WebM · OGV · GIF</p>
  </div>
</div>"#,
            brand = icons::brand_mark(44),
            play = icons::film(15),
            file_img = icons::file_image(15),
            folder = icons::folder_open(15),
        ));
        drop(s);
        state.borrow_mut().mounted_stage_key.clear();
        return;
    }

    let c = clip.unwrap();
    let trim = s.selected_trim().unwrap_or(TrimRange {
        start: 0.0,
        end: c.duration,
    });
    let trim_len = (trim.end - trim.start).max(0.0);
    let trimmed = trim_len < c.duration - 0.05 || trim.start > 0.001;

    let stage_key = format!("{}:{}", c.id, if show_result { "res" } else { "src" });
    let need_rebuild_stage = s.mounted_stage_key != stage_key || by_id("gs-stage").is_none();

    if need_rebuild_stage {
        let media_html = if let (true, Some(res)) = (show_result, result) {
            format!(
                r#"<img class="preview-gif" src="{}" alt="Exported GIF: {}" draggable="false" />
<span class="stage-badge is-result"><span class="stage-badge-dot"></span>{} frames</span>"#,
                escape_html(&res.blob_url),
                escape_html(&res.file_name),
                res.frame_count
            )
        } else {
            let media_el = match &c.source {
                MediaSource::Video { object_url } => format!(
                    r#"<video id="gs-video" class="preview-video" src="{}" muted playsinline preload="auto" data-action="toggle-play"></video>"#,
                    escape_html(object_url)
                ),
                MediaSource::Gif { .. } => format!(
                    r#"<canvas id="gs-gif-canvas" class="preview-video" width="{}" height="{}" data-action="toggle-play"></canvas>"#,
                    c.width, c.height
                ),
            };
            format!(
                r#"<div class="crop-viewport" id="gs-crop-viewport">{media_el}</div>
<div id="gs-overlay-host"></div>
<button type="button" class="stage-play-button" id="gs-stage-play" data-action="toggle-play" aria-label="Play preview">{}</button>
<span class="stage-badge" id="gs-stage-badge"></span>"#,
                icons::play_filled(18)
            )
        };

        pane.set_inner_html(&format!(
            r#"<div class="preview-head" id="gs-preview-head">
  <div class="preview-heading">{heading_html}</div>
  {head_meta_html}
</div>
<div class="stage has-media" id="gs-stage">
  <div class="media-frame" id="gs-media-frame">
    {media_html}
    <div id="gs-job-host"></div>
  </div>
</div>
<div id="gs-bottom-bar"></div>"#
        ));

        drop(s);
        state.borrow_mut().mounted_stage_key = stage_key;

        // If GIF clip, draw initial frame right away; if Video clip, seek to trim start.
        draw_gif_canvas_at_current_time(&state.borrow());
        if let Some(video) = get_preview_video() {
            let start = state.borrow().current_time;
            let _ = video.set_current_time(start);
        }
    } else {
        // Update header in-place without destroying <video> or <canvas>!
        if let Some(head) = by_id("gs-preview-head") {
            head.set_inner_html(&format!(
                r#"<div class="preview-heading">{heading_html}</div>{head_meta_html}"#
            ));
        }
        drop(s);
    }

    // Update dynamic frame sizing, crop viewport, overlay/crop editor, play button, job card, and bottom bar
    let s = state.borrow();
    sync_stage_layout(&s);
    sync_stage_overlays(&s);
    sync_bottom_bar(&s, trimmed, trim_len, crop_active, editing_crop);
}

fn sync_stage_layout(s: &AppState) {
    let Some(clip) = s.selected_clip() else {
        return;
    };
    let Some(stage) = by_id("gs-stage") else {
        return;
    };
    let Some(frame_el) = by_id("gs-media-frame").and_then(|e| e.dyn_into::<HtmlElement>().ok()) else {
        return;
    };
    let result = s.selected_result();
    let show_result = s.preview_mode == PreviewMode::Result && result.is_some();
    let crop = s.selected_crop();
    let crop_active = crop.map(|c| c.is_active()).unwrap_or(false);
    let editing_crop = s.crop_editing && !show_result && s.job.is_none();

    let aspect = if let (true, Some(res)) = (show_result, result) {
        res.width as f64 / res.height.max(1) as f64
    } else if let (true, Some(cr), false) = (crop_active, crop, editing_crop) {
        (cr.width * clip.width as f64) / (cr.height * clip.height as f64).max(1.0)
    } else {
        clip.width as f64 / clip.height.max(1) as f64
    };

    let rect = stage.get_bounding_client_rect();
    // Subtract stage padding (24px each side)
    let avail_w = (rect.width() - 48.0).max(120.0);
    let avail_h = (rect.height() - 48.0).max(120.0);
    let (fw, fh) = compute_frame_fit(avail_w, avail_h, aspect);

    let _ = frame_el.style().set_property("width", &format!("{fw}px"));
    let _ = frame_el.style().set_property("height", &format!("{fh}px"));
    let _ = frame_el.class_list().toggle_with_force("is-result", show_result);
    let _ = frame_el.class_list().toggle_with_force("is-working", s.job.is_some());

    if let Some(vp) = by_id("gs-crop-viewport").and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        if let (Some(cr), true, false) = (crop, crop_active, editing_crop) {
            let _ = vp.style().set_property("left", &format!("{:.4}%", (-cr.x / cr.width) * 100.0));
            let _ = vp.style().set_property("top", &format!("{:.4}%", (-cr.y / cr.height) * 100.0));
            let _ = vp.style().set_property("width", &format!("{:.4}%", 100.0 / cr.width));
            let _ = vp.style().set_property("height", &format!("{:.4}%", 100.0 / cr.height));
        } else {
            let _ = vp.style().remove_property("left");
            let _ = vp.style().remove_property("top");
            let _ = vp.style().remove_property("width");
            let _ = vp.style().remove_property("height");
        }
    }
}

fn sync_stage_overlays(s: &AppState) {
    let Some(clip) = s.selected_clip() else {
        return;
    };
    let result = s.selected_result();
    let show_result = s.preview_mode == PreviewMode::Result && result.is_some();
    let crop = s.selected_crop();
    let crop_active = crop.map(|c| c.is_active()).unwrap_or(false);
    let editing_crop = s.crop_editing && !show_result && s.job.is_none();

    if !show_result {
        // Play button visibility
        if let Some(btn) = by_id("gs-stage-play") {
            let hide = s.playing || s.job.is_some() || editing_crop;
            let _ = btn.class_list().toggle_with_force("is-hidden", hide);
        }

        // Stage badge
        if let Some(badge) = by_id("gs-stage-badge") {
            let hide = s.job.is_some() || editing_crop;
            let _ = badge.class_list().toggle_with_force("is-hidden", hide);
            if !hide {
                let trim = s.selected_trim().unwrap_or(TrimRange {
                    start: 0.0,
                    end: clip.duration,
                });
                let trim_len = (trim.end - trim.start).max(0.0);
                let trimmed = trim_len < clip.duration - 0.05 || trim.start > 0.001;
                let dur_label = if trimmed {
                    format!("{} selection", format_duration(trim_len, true))
                } else {
                    format_duration(clip.duration, false)
                };
                let crop_suffix = if crop_active { " · cropped" } else { "" };
                badge.set_inner_html(&format!(
                    r#"<span class="stage-badge-dot"></span>{dur_label}{crop_suffix}"#
                ));
            }
        }

        // Text overlay OR Crop editor
        if let Some(host) = by_id("gs-overlay-host") {
            if editing_crop {
                let cr = crop.unwrap_or(CropRect::FULL);
                let px_w = (cr.width * clip.width as f64).round() as u32;
                let px_h = (cr.height * clip.height as f64).round() as u32;
                let handles = ["nw", "n", "ne", "e", "se", "s", "sw", "w"]
                    .iter()
                    .map(|h| format!(r#"<span class="crop-handle is-{h}" data-crop="{h}"></span>"#))
                    .collect::<String>();
                host.set_inner_html(&format!(
                    r#"<div class="crop-editor" id="gs-crop-editor">
  <div class="crop-box" data-crop="move" role="group" tabindex="0" style="left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%;">
    <span class="crop-grid" aria-hidden="true"></span>
    {handles}
    <span class="crop-size">{px_w} × {px_h}</span>
  </div>
</div>"#,
                    cr.x * 100.0,
                    cr.y * 100.0,
                    cr.width * 100.0,
                    cr.height * 100.0,
                ));
            } else {
                let (frame_w, frame_h) = by_id("gs-media-frame")
                    .map(|e| {
                        let r = e.get_bounding_client_rect();
                        (r.width().max(160.0), r.height().max(120.0))
                    })
                    .unwrap_or((480.0, 320.0));
                let cap_size = media::caption_font_size(frame_h, &s.settings);
                let at_top = media::caption_at_top(&s.settings);
                let cap_pos = if at_top { "is-top" } else { "is-bottom" };
                // Mirror the export: lift the caption above a bottom title/credit.
                let lift = if at_top {
                    0.0
                } else {
                    media::create_canvas(1, 1)
                        .map(|(_, ctx)| media::bottom_text_extent(&ctx, frame_w, frame_h, &s.settings))
                        .unwrap_or(0.0)
                };
                let cap_bottom = if lift > 0.0 {
                    format!(";bottom:{:.1}px", lift + (frame_h * 0.055).clamp(6.0, 64.0) * 0.5)
                } else {
                    String::new()
                };
                host.set_inner_html(&format!(
                    r#"{}<div class="caption-live {cap_pos} is-hidden" id="gs-caption-live" data-text="" style="font-size:{cap_size:.1}px{cap_bottom}"><span></span></div>"#,
                    build_text_overlay_html(&s.settings, frame_h)
                ));
                sync_caption_live(s);
            }
        }
    }

    // Job overlay
    if let Some(job_host) = by_id("gs-job-host") {
        if let Some(job) = &s.job {
            let (title, note) = match job.stage.as_str() {
                "analyzing" => (
                    "Analyzing colors",
                    "Sampling frames to build the palette",
                ),
                "rendering" => (
                    "Encoding",
                    "Quantizing and writing frames",
                ),
                "finalizing" => ("Finalizing", "Writing the GIF file"),
                _ => ("Done", "Preparing the GIF"),
            };
            let indet = job.percent.is_none();
            let indet_cls = if indet { " is-indeterminate" } else { "" };
            let width_style = job
                .percent
                .map(|p| format!(r#" style="width:{p:.1}%""#))
                .unwrap_or_default();
            let pct_label = job
                .percent
                .map(|p| format!("{}%", p.round() as u32))
                .unwrap_or_else(|| "Working…".to_string());
            let cancel_html = if job.cancelling {
                r#"<span class="job-cancelling">Cancelling…</span>"#.to_string()
            } else {
                r#"<button type="button" class="job-cancel" data-action="cancel-export">Cancel</button>"#.to_string()
            };
            job_host.set_inner_html(&format!(
                r#"<div class="job-overlay">
  <div class="job-card" role="status" aria-live="polite">
    <div class="job-heading">
      <span class="job-spinner">{}</span>
      <div class="job-copy"><strong>{title}</strong><span>{note}</span></div>
      {cancel_html}
    </div>
    <div class="job-progress{indet_cls}"><span{width_style}></span></div>
    <div class="job-foot"><span>{}</span><span>{pct_label}</span></div>
  </div>
</div>"#,
                icons::loader_spin(17),
                escape_html(&job.message)
            ));
        } else {
            job_host.set_inner_html("");
        }
    }
}

fn build_text_overlay_html(settings: &AppSettings, height: f64) -> String {
    let title = settings.title_text.trim();
    let credit = settings.credit_text.trim();
    if title.is_empty() && credit.is_empty() {
        return String::new();
    }
    let margin_x = (height * 0.065).max(8.0);
    let margin_y = (height * 0.06).max(6.0);
    let title_size = (height * 0.083 * (settings.text_scale as f64 / 100.0)).clamp(8.0, 160.0);
    let credit_size = (height * 0.039 * (settings.text_scale as f64 / 100.0)).clamp(6.0, 72.0);
    let title_on_top = settings.title_position == TitlePosition::Top;
    let shadow = format!(
        "0 {:.1}px {:.1}px rgba(0, 0, 0, 0.9)",
        (height / 500.0).max(1.0),
        (height * 0.008).max(2.0)
    );
    let font_family = match settings.typeface {
        Typeface::Serif => r#"Georgia, 'Times New Roman', serif"#,
        Typeface::Sans => r#"Arial, 'Helvetica Neue', Helvetica, sans-serif"#,
    };

    let top_has = if title_on_top { !title.is_empty() } else { !credit.is_empty() };
    let bot_has = if title_on_top { !credit.is_empty() } else { !title.is_empty() };
    let top_kind = if title_on_top { "title" } else { "credit" };
    let bot_kind = if title_on_top { "credit" } else { "title" };
    let top_text = if title_on_top { title } else { credit };
    let bot_text = if title_on_top { credit } else { title };
    let top_size = if title_on_top { title_size } else { credit_size };
    let bot_size = if title_on_top { credit_size } else { title_size };

    let mut html = String::from(r#"<div class="text-overlay" aria-hidden="true">"#);
    if settings.text_style == TextStyle::Scrim && top_has {
        html.push_str(r#"<span class="preview-scrim is-top"></span>"#);
    }
    if settings.text_style == TextStyle::Scrim && bot_has {
        html.push_str(r#"<span class="preview-scrim is-bottom"></span>"#);
    }
    if top_has {
        html.push_str(&format!(
            r#"<div class="overlay-slot is-{top_kind} is-top" style="padding:{margin_y:.1}px {margin_x:.1}px;font-family:{font_family};font-size:{top_size:.1}px;text-shadow:{shadow};"><span>{}</span></div>"#,
            escape_html(top_text)
        ));
    }
    if bot_has {
        html.push_str(&format!(
            r#"<div class="overlay-slot is-{bot_kind} is-bottom" style="padding:{margin_y:.1}px {margin_x:.1}px;font-family:{font_family};font-size:{bot_size:.1}px;text-shadow:{shadow};"><span>{}</span></div>"#,
            escape_html(bot_text)
        ));
    }
    html.push_str("</div>");
    html
}

fn sync_bottom_bar(
    s: &AppState,
    trimmed: bool,
    trim_len: f64,
    crop_active: bool,
    editing_crop: bool,
) {
    let Some(host) = by_id("gs-bottom-bar") else {
        return;
    };
    let Some(clip) = s.selected_clip() else {
        host.set_inner_html("");
        return;
    };
    if s.job.is_some() {
        host.set_inner_html("");
        return;
    }

    let result = s.selected_result();
    let show_result = s.preview_mode == PreviewMode::Result && result.is_some();

    if let (true, Some(res)) = (show_result, result) {
        host.set_inner_html(&format!(
            r#"<div class="result-bar">
  <div class="result-info">
    <span class="result-check">{check}</span>
    <div class="result-copy">
      <strong>GIF exported</strong>
      <span>{name} · {dims} · {dur} · {size}</span>
    </div>
  </div>
  <div class="result-actions">
    <button type="button" class="button button-quiet button-small" data-action="open-result">{ext} Open</button>
    <button type="button" class="button button-primary button-small" data-action="download-result">{dl} Download GIF</button>
  </div>
</div>"#,
            check = icons::check(15),
            name = escape_html(&res.file_name),
            dims = format_dimensions(res.width, res.height),
            dur = format_duration(res.duration, true),
            size = format_bytes(res.file_size),
            ext = icons::external_link(13),
            dl = icons::download(13),
        ));
        return;
    }

    let trim = s.selected_trim().unwrap_or(TrimRange {
        start: 0.0,
        end: clip.duration,
    });
    let dur = clip.duration.max(0.01);
    let start_pct = (trim.start / dur * 100.0).clamp(0.0, 100.0);
    let end_pct = (trim.end / dur * 100.0).clamp(start_pct, 100.0);
    let play_pct = (s.current_time.clamp(trim.start, trim.end) / dur * 100.0).clamp(0.0, 100.0);

    let play_icon = if s.playing {
        icons::pause_filled(15)
    } else {
        icons::play_filled(15)
    };
    let in_disabled = if s.current_time >= trim.end - MIN_TRIM_GAP {
        " disabled"
    } else {
        ""
    };
    let out_disabled = if s.current_time <= trim.start + MIN_TRIM_GAP {
        " disabled"
    } else {
        ""
    };
    let reset_trim_disabled = if trimmed { "" } else { " disabled" };

    let crop_tools_html = if editing_crop {
        let mut aspects_html = String::new();
        for aspect in CropAspect::ALL {
            let active = s.crop_aspect == aspect;
            let cls = if active { " is-active" } else { "" };
            aspects_html.push_str(&format!(
                r#"<button type="button" role="radio" aria-checked="{active}" class="crop-aspect{cls}" data-action="set-crop-aspect" data-value="{}">{}</button>"#,
                aspect.id(),
                aspect.label()
            ));
        }
        let reset_crop_disabled = if crop_active { "" } else { " disabled" };
        format!(
            r#"<span class="trim-tools-label">{} Crop</span>
<div class="crop-aspects" role="radiogroup" aria-label="Crop aspect ratio">{aspects_html}</div>
<button type="button" class="text-button" data-action="reset-crop"{reset_crop_disabled} title="Use the whole frame">{} Reset</button>
<button type="button" class="text-button is-strong" data-action="done-crop" title="Finish cropping (Return)">{} Done</button>"#,
            icons::crop(12),
            icons::rotate_ccw(11),
            icons::check(11),
        )
    } else {
        let strong = if crop_active { " is-strong" } else { "" };
        let label = if crop_active { "Edit crop" } else { "Crop" };
        let clear_btn = if crop_active {
            format!(
                r#"<button type="button" class="text-button" data-action="reset-crop" title="Remove the crop">{} Clear</button>"#,
                icons::rotate_ccw(11)
            )
        } else {
            String::new()
        };
        format!(
            r#"<button type="button" class="text-button{strong}" data-action="toggle-crop" title="Crop to a section of the frame (C)">{} {label} <kbd>C</kbd></button>{clear_btn}"#,
            icons::crop(11)
        )
    };

    host.set_inner_html(&format!(
        r#"<div class="transport">
  <div class="transport-main">
    <button type="button" class="transport-play" id="gs-transport-play" data-action="toggle-play" aria-label="Play or pause preview">{play_icon}</button>
    <div class="timeline-wrap">
      <div class="timeline" id="gs-timeline">
        <div class="timeline-track" id="gs-timeline-track">
          <span class="timeline-selection" id="gs-tl-sel" style="left:{start_pct:.3}%;width:{:.3}%;"></span>
          <span class="timeline-playhead" id="gs-tl-play" style="left:{play_pct:.3}%;"></span>
          <div class="trim-handle trim-handle-start" id="gs-tl-start" style="left:{start_pct:.3}%;" data-handle="start" role="slider" aria-label="Trim in point" tabindex="0"><span></span></div>
          <div class="trim-handle trim-handle-end" id="gs-tl-end" style="left:{end_pct:.3}%;" data-handle="end" role="slider" aria-label="Trim out point" tabindex="0"><span></span></div>
        </div>
      </div>
      <div class="timeline-meta">
        <span class="time-readout" id="gs-time-cur">{}</span>
        <span class="trim-readout" id="gs-trim-readout">
          <span class="trim-dot"></span>{}<span class="trim-arrow">→</span>{}<strong>{}</strong>
        </span>
        <span class="time-readout is-total">{}</span>
      </div>
    </div>
  </div>
  <div class="transport-footer">
    <div class="trim-tools">
      <span class="trim-tools-label">{} Trim</span>
      <button type="button" class="text-button" data-action="set-in"{in_disabled} title="Set the in point at the playhead (I)">Set in <kbd>I</kbd></button>
      <button type="button" class="text-button" data-action="set-out"{out_disabled} title="Set the out point at the playhead (O)">Set out <kbd>O</kbd></button>
      <button type="button" class="text-button" data-action="reset-trim"{reset_trim_disabled} title="Use the whole clip">{} Reset</button>
    </div>
    <div class="trim-tools crop-tools">{crop_tools_html}</div>
  </div>
</div>"#,
        (end_pct - start_pct).max(0.0),
        format_duration(s.current_time, true),
        format_duration(trim.start, true),
        format_duration(trim.end, true),
        format_duration(trim_len, true),
        format_duration(clip.duration, true),
        icons::scissors(12),
        icons::rotate_ccw(11),
    ));
}

/// Fast-path timeline visual update called on every animation frame during playback or dragging.
fn update_timeline_visuals(s: &AppState) {
    sync_caption_live(s);
    let Some(clip) = s.selected_clip() else {
        return;
    };
    let trim = s.selected_trim().unwrap_or(TrimRange {
        start: 0.0,
        end: clip.duration,
    });
    let dur = clip.duration.max(0.01);
    let start_pct = (trim.start / dur * 100.0).clamp(0.0, 100.0);
    let end_pct = (trim.end / dur * 100.0).clamp(start_pct, 100.0);
    let play_pct = (s.current_time.clamp(trim.start, trim.end) / dur * 100.0).clamp(0.0, 100.0);

    if let Some(el) = by_id("gs-tl-sel").and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.style().set_property("left", &format!("{start_pct:.3}%"));
        let _ = el
            .style()
            .set_property("width", &format!("{:.3}%", (end_pct - start_pct).max(0.0)));
    }
    if let Some(el) = by_id("gs-tl-start").and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.style().set_property("left", &format!("{start_pct:.3}%"));
    }
    if let Some(el) = by_id("gs-tl-end").and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.style().set_property("left", &format!("{end_pct:.3}%"));
    }
    if let Some(el) = by_id("gs-tl-play").and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
        let _ = el.style().set_property("left", &format!("{play_pct:.3}%"));
    }
    set_text("gs-time-cur", &format_duration(s.current_time, true));
    if let Some(el) = by_id("gs-trim-readout") {
        let trim_len = (trim.end - trim.start).max(0.0);
        el.set_inner_html(&format!(
            r#"<span class="trim-dot"></span>{}<span class="trim-arrow">→</span>{}<strong>{}</strong>"#,
            format_duration(trim.start, true),
            format_duration(trim.end, true),
            format_duration(trim_len, true),
        ));
    }
}

fn get_preview_video() -> Option<HtmlVideoElement> {
    by_id("gs-video").and_then(|e| e.dyn_into::<HtmlVideoElement>().ok())
}

fn draw_gif_canvas_at_current_time(s: &AppState) {
    let Some(clip) = s.selected_clip() else {
        return;
    };
    let MediaSource::Gif { frames } = &clip.source else {
        return;
    };
    let Some(canvas) = by_id("gs-gif-canvas").and_then(|e| e.dyn_into::<HtmlCanvasElement>().ok())
    else {
        return;
    };
    let Ok(Some(ctx_obj)) = canvas.get_context("2d") else {
        return;
    };
    let Ok(ctx) = ctx_obj.dyn_into::<CanvasRenderingContext2d>() else {
        return;
    };
    let t = s.current_time;
    let frame = frames
        .iter()
        .find(|f| t >= f.start_time && t < f.end_time)
        .or_else(|| frames.last());
    if let Some(f) = frame {
        if let Ok(img) = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(&f.rgba),
            clip.width,
            clip.height,
        ) {
            let _ = ctx.put_image_data(&img, 0.0, 0.0);
        }
    }
}

fn pause_playback(state: &Rc<RefCell<AppState>>) {
    if let Some(video) = get_preview_video() {
        let _ = video.pause();
    }
    let was_playing = {
        let mut s = state.borrow_mut();
        let p = s.playing;
        s.playing = false;
        s.last_tick_ms = None;
        p
    };
    if was_playing {
        let s = state.borrow();
        sync_stage_overlays(&s);
        if let Some(btn) = by_id("gs-transport-play") {
            btn.set_inner_html(&icons::play_filled(15));
        }
    }
}

fn toggle_playback(state: &Rc<RefCell<AppState>>) {
    let is_playing = state.borrow().playing;
    if is_playing {
        pause_playback(state);
        return;
    }

    let (is_video, start_time) = {
        let mut s = state.borrow_mut();
        let Some(clip) = s.selected_clip() else {
            return;
        };
        if s.preview_mode == PreviewMode::Result || s.job.is_some() || s.crop_editing {
            return;
        }
        let is_video = matches!(clip.source, MediaSource::Video { .. });
        let trim = s.selected_trim().unwrap_or(TrimRange {
            start: 0.0,
            end: clip.duration,
        });
        if s.current_time < trim.start + 0.01 || s.current_time >= trim.end - 0.02 {
            s.current_time = trim.start;
        }
        s.playing = true;
        s.last_tick_ms = None;
        (is_video, s.current_time)
    };

    if is_video {
        if let Some(video) = get_preview_video() {
            video.set_current_time(start_time);
            let _ = video.play();
        }
    }

    let s = state.borrow();
    sync_stage_overlays(&s);
    if let Some(btn) = by_id("gs-transport-play") {
        btn.set_inner_html(&icons::pause_filled(15));
    }
}

fn seek_to(state: &Rc<RefCell<AppState>>, time: f64) {
    let clamped = {
        let mut s = state.borrow_mut();
        let Some(trim) = s.selected_trim() else {
            return;
        };
        let next = time.clamp(trim.start, trim.end);
        s.current_time = next;
        next
    };
    if let Some(video) = get_preview_video() {
        video.set_current_time(clamped);
    }
    let s = state.borrow();
    draw_gif_canvas_at_current_time(&s);
    update_timeline_visuals(&s);
}

fn start_raf_loop(state: Rc<RefCell<AppState>>) {
    let f: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let g = f.clone();

    *g.borrow_mut() = Some(Closure::wrap(Box::new(move |now_ms: f64| {
        maybe_save_library(&state, now_ms);
        let should_render_stopped = {
            let mut s = state.borrow_mut();
            let mut stopped = false;
            if s.playing {
                if let Some(clip) = s.selected_clip().cloned() {
                    let trim = s.selected_trim().unwrap_or(TrimRange {
                        start: 0.0,
                        end: clip.duration,
                    });
                    match clip.source {
                        MediaSource::Video { .. } => {
                            if let Some(video) = get_preview_video() {
                                let t = video.current_time();
                                if t >= trim.end || video.ended() {
                                    if s.settings.loop_forever {
                                        video.set_current_time(trim.start);
                                        let _ = video.play();
                                        s.current_time = trim.start;
                                    } else {
                                        let _ = video.pause();
                                        s.current_time = trim.end;
                                        s.playing = false;
                                        stopped = true;
                                    }
                                } else if t >= trim.start {
                                    s.current_time = t;
                                }
                            }
                        }
                        MediaSource::Gif { .. } => {
                            let dt = match s.last_tick_ms {
                                Some(prev) => ((now_ms - prev) / 1000.0).clamp(0.0, 0.1),
                                None => 0.0,
                            };
                            s.last_tick_ms = Some(now_ms);
                            let mut next = s.current_time + dt;
                            if next >= trim.end {
                                if s.settings.loop_forever {
                                    next = trim.start;
                                } else {
                                    next = trim.end;
                                    s.playing = false;
                                    stopped = true;
                                }
                            }
                            s.current_time = next;
                            draw_gif_canvas_at_current_time(&s);
                        }
                    }
                    update_timeline_visuals(&s);
                }
            }
            stopped
        };

        if should_render_stopped {
            let s = state.borrow();
            sync_stage_overlays(&s);
            if let Some(btn) = by_id("gs-transport-play") {
                btn.set_inner_html(&icons::play_filled(15));
            }
        }

        if let Some(win) = web_sys::window() {
            if let Some(cb) = f.borrow().as_ref() {
                let _ = win.request_animation_frame(cb.as_ref().unchecked_ref());
            }
        }
    }) as Box<dyn FnMut(f64)>));

    if let Some(win) = web_sys::window() {
        if let Some(cb) = g.borrow().as_ref() {
            let _ = win.request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }
}

fn import_files_list(state: Rc<RefCell<AppState>>, files: Vec<web_sys::File>) {
    if files.is_empty() {
        return;
    }
    if state.borrow().job.is_some() {
        push_toast(
            &state,
            ToastKind::Info,
            "Export in progress",
            Some("Wait for the current GIF to finish before importing more clips.".to_string()),
        );
        return;
    }
    if state.borrow().importing {
        return;
    }

    let supported: Vec<web_sys::File> = files
        .into_iter()
        .filter(media::is_supported_media_file)
        .collect();
    if supported.is_empty() {
        push_toast(
            &state,
            ToastKind::Info,
            "No supported clips found",
            Some("Choose an MP4, MOV, WebM, or GIF file.".to_string()),
        );
        return;
    }

    state.borrow_mut().importing = true;
    render_sidebar(&state.borrow());

    spawn_local(async move {
        let mut added: Vec<ClipAsset> = Vec::new();
        let mut errors: Vec<String> = Vec::new();

        let mut to_store: Vec<(String, web_sys::File)> = Vec::new();
        for file in supported {
            let id = state.borrow_mut().alloc_id("clip");
            match media::import_file(file.clone(), id.clone()).await {
                Ok(asset) => {
                    to_store.push((id, file));
                    added.push(asset);
                }
                Err(err) => errors.push(err),
            }
        }

        let added_count = added.len();
        let first_name = added.first().map(|c| c.file_name.clone());
        let first_is_gif = added.first().map(|c| c.extension == "GIF").unwrap_or(false);

        // Select the first newly imported clip so it shows up on the stage right away.
        let first_new = added.first().map(|c| c.id.clone());
        if first_new.is_some() {
            pause_playback(&state);
        }
        {
            let mut s = state.borrow_mut();
            s.importing = false;
            for clip in added {
                let id = clip.id.clone();
                let dur = clip.duration;
                s.trims.entry(id.clone()).or_insert(TrimRange {
                    start: 0.0,
                    end: dur,
                });
                s.clips.push(clip);
            }
            if let Some(id) = first_new {
                s.selected_id = Some(id);
                s.current_time = 0.0;
                s.preview_mode = PreviewMode::Source;
                s.crop_editing = false;
                s.crop_aspect = CropAspect::Free;
            }
        }

        render_all(&state);

        // Keep the files in this browser so the library survives a reload.
        if !to_store.is_empty() {
            let st = state.clone();
            spawn_local(async move {
                let mut failed: Option<String> = None;
                for (id, file) in to_store {
                    let key = crate::library::new_clip_key();
                    match crate::library::put(&key, &file).await {
                        Ok(()) => {
                            let removed = {
                                let mut s = st.borrow_mut();
                                let still_here = s.clips.iter().any(|c| c.id == id);
                                if still_here {
                                    s.store_keys.insert(id, key.clone());
                                }
                                !still_here
                            };
                            // Removed while it was being saved.
                            if removed {
                                crate::library::delete(&key).await;
                            }
                        }
                        Err(e) => failed = Some(format!("{}: {e}", file.name())),
                    }
                }
                if let Some(detail) = failed {
                    push_toast(
                        &st,
                        ToastKind::Info,
                        "Couldn’t keep a clip for next time",
                        Some(format!("{detail} It still works for this session.")),
                    );
                }
            });
        }

        if added_count > 0 {
            let title = if added_count == 1 {
                if first_is_gif {
                    "GIF added".to_string()
                } else {
                    "Clip added".to_string()
                }
            } else {
                format!("{added_count} clips added")
            };
            let detail = if added_count == 1 {
                first_name
            } else {
                Some("They’re ready in your library.".to_string())
            };
            push_toast(&state, ToastKind::Success, &title, detail);
        }

        if !errors.is_empty() {
            let detail = if errors.len() == 1 {
                errors[0].clone()
            } else {
                format!("{} (+{} more)", errors[0], errors.len() - 1)
            };
            push_toast(
                &state,
                ToastKind::Error,
                if added_count > 0 {
                    "Some files couldn’t be imported"
                } else {
                    "Couldn’t import those files"
                },
                Some(detail),
            );
        }
    });
}

fn load_demo_clip(state: Rc<RefCell<AppState>>) {
    if state.borrow().job.is_some() || state.borrow().importing {
        return;
    }
    let id = state.borrow_mut().alloc_id("clip");
    match media::create_demo_clip_asset(id) {
        Ok(clip) => {
            let cid = clip.id.clone();
            let dur = clip.duration;
            {
                let mut s = state.borrow_mut();
                s.trims.insert(cid.clone(), TrimRange { start: 0.0, end: dur });
                s.clips.push(clip);
                s.selected_id = Some(cid);
                s.current_time = 0.0;
                s.preview_mode = PreviewMode::Source;
                s.crop_editing = false;
            }
            render_all(&state);
            push_toast(
                &state,
                ToastKind::Success,
                "Sample clip loaded",
                None,
            );
        }
        Err(err) => {
            push_toast(&state, ToastKind::Error, "Couldn't create sample clip", Some(err));
        }
    }
}

fn start_export(state: Rc<RefCell<AppState>>) {
    pause_playback(&state);
    let (clip, trim, crop, settings, captions, job_id, cancel_flag) = {
        let mut s = state.borrow_mut();
        if s.job.is_some() {
            return;
        }
        let Some(clip) = s.selected_clip().cloned() else {
            return;
        };
        let trim = s.selected_trim().unwrap_or(TrimRange {
            start: 0.0,
            end: clip.duration,
        });
        if trim.end - trim.start < MIN_TRIM_GAP {
            drop(s);
            push_toast(
                &state,
                ToastKind::Error,
                "That trim is too short",
                Some("Choose at least a tenth of a second and try again.".to_string()),
            );
            return;
        }
        let crop = s.selected_crop();
        let settings = s.settings.clone();
        let captions = s.selected_captions().to_vec();
        let job_id = s.alloc_id("job");
        let cancel_flag = Rc::new(Cell::new(false));
        s.cancel_flag = cancel_flag.clone();
        s.crop_editing = false;
        s.preview_mode = PreviewMode::Source;
        s.job = Some(ActiveJob {
            id: job_id.clone(),
            stage: "analyzing".to_string(),
            percent: None,
            message: "Preparing frames…".to_string(),
            cancelling: false,
        });
        (clip, trim, crop, settings, captions, job_id, cancel_flag)
    };

    render_all(&state);

    let clip_id = clip.id.clone();
    spawn_local(async move {
        let state_prog = state.clone();
        let jid = job_id.clone();
        let res = media::export_clip_to_gif(
            &clip,
            trim,
            crop,
            &settings,
            &captions,
            cancel_flag,
            move |stage, percent, message| {
                {
                    let mut s = state_prog.borrow_mut();
                    if let Some(job) = s.job.as_mut() {
                        if job.id == jid {
                            job.stage = stage.to_string();
                            job.percent = percent;
                            job.message = message.to_string();
                        }
                    }
                }
                let s = state_prog.borrow();
                sync_stage_overlays(&s);
                sync_export_panel(&s, None, 0, 0.0);
            },
        )
        .await;

        match res {
            Ok(exported) => {
                let detail = format!("{} · {}", exported.file_name, format_bytes(exported.file_size));
                {
                    let mut s = state.borrow_mut();
                    let raw = estimate_gif_bytes(exported.width, exported.height, exported.frame_count, &settings, 1.0);
                    if raw > 0 && exported.file_size > 0 {
                        s.size_calibration.insert(clip_id.clone(), exported.file_size as f64 / raw as f64);
                    }
                    if let Some(old) = s.results.insert(clip_id.clone(), exported) {
                        let _ = Url::revoke_object_url(&old.blob_url);
                    }
                    s.job = None;
                    if s.selected_id.as_deref() == Some(&clip_id) {
                        s.preview_mode = PreviewMode::Result;
                    }
                }
                render_all(&state);
                push_toast(&state, ToastKind::Success, "Export complete", Some(detail));
            }
            Err(err) => {
                {
                    let mut s = state.borrow_mut();
                    s.job = None;
                }
                render_all(&state);
                if err.contains(CANCELLED_ERROR) {
                    push_toast(
                        &state,
                        ToastKind::Info,
                        "Export cancelled",
                        Some("No GIF was created.".to_string()),
                    );
                } else {
                    push_toast(&state, ToastKind::Error, "Export failed", Some(err));
                }
            }
        }
    });
}

fn cancel_export(state: &Rc<RefCell<AppState>>) {
    let mut s = state.borrow_mut();
    if let Some(job) = s.job.as_mut() {
        if !job.cancelling {
            job.cancelling = true;
            s.cancel_flag.set(true);
            drop(s);
            let s = state.borrow();
            sync_stage_overlays(&s);
            sync_export_panel(&s, None, 0, 0.0);
        }
    }
}

fn trigger_file_input(id: &str) {
    if let Some(input) = by_id(id).and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
        input.set_value("");
        input.click();
    }
}

fn attach_listeners(state: Rc<RefCell<AppState>>) {
    let document = doc();
    let window = web_sys::window().expect("window");

    // 1. File input change listeners
    for input_id in ["gs-input-video", "gs-input-gif", "gs-input-folder"] {
        if let Some(input) = by_id(input_id) {
            let st = state.clone();
            let cb = Closure::wrap(Box::new(move |ev: Event| {
                let Some(target) = ev.target().and_then(|t| t.dyn_into::<HtmlInputElement>().ok())
                else {
                    return;
                };
                let Some(list) = target.files() else {
                    return;
                };
                let mut files = Vec::new();
                for i in 0..list.length() {
                    if let Some(f) = list.item(i) {
                        files.push(f);
                    }
                }
                import_files_list(st.clone(), files);
            }) as Box<dyn FnMut(Event)>);
            let _ = input.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref());
            cb.forget();
        }
    }

    // 2. Delegated click handler on #gs-shell
    if let Some(shell) = by_id("gs-shell") {
        let st = state.clone();
        let cb = Closure::wrap(Box::new(move |ev: Event| {
            let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            let Ok(Some(action_el)) = target.closest("[data-action]") else {
                return;
            };
            let action = action_el.get_attribute("data-action").unwrap_or_default();
            let value = action_el.get_attribute("data-value").unwrap_or_default();

            match action.as_str() {
                "import-videos" => trigger_file_input("gs-input-video"),
                "import-gifs" => trigger_file_input("gs-input-gif"),
                "import-folder" => trigger_file_input("gs-input-folder"),
                "load-demo" => load_demo_clip(st.clone()),
                "select-clip" => {
                    if st.borrow().job.is_some() {
                        push_toast(
                            &st,
                            ToastKind::Info,
                            "Export in progress",
                            Some("You can switch clips when this GIF is finished.".to_string()),
                        );
                        return;
                    }
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        s.selected_id = Some(value.clone());
                        s.preview_mode = PreviewMode::Source;
                        s.crop_editing = false;
                        s.crop_aspect = CropAspect::Free;
                        s.current_time = s.trims.get(&value).map(|t| t.start).unwrap_or(0.0);
                    }
                    render_all(&st);
                }
                "remove-clip" => {
                    ev.stop_propagation();
                    if st.borrow().job.is_some() {
                        push_toast(&st, ToastKind::Info, "Export in progress", None);
                        return;
                    }
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        if let Some(idx) = s.clips.iter().position(|c| c.id == value) {
                            let removed = s.clips.remove(idx);
                            if let MediaSource::Video { object_url } = removed.source {
                                let _ = Url::revoke_object_url(&object_url);
                            }
                            s.trims.remove(&value);
                            s.crops.remove(&value);
                            s.captions.remove(&value);
                            if let Some(key) = s.store_keys.remove(&value) {
                                spawn_local(async move { crate::library::delete(&key).await });
                            }
                            if let Some(res) = s.results.remove(&value) {
                                let _ = Url::revoke_object_url(&res.blob_url);
                            }
                            if s.selected_id.as_deref() == Some(&value) {
                                s.selected_id = s
                                    .clips
                                    .get(idx.min(s.clips.len().saturating_sub(1)))
                                    .map(|c| c.id.clone());
                                s.preview_mode = PreviewMode::Source;
                                s.crop_editing = false;
                                s.current_time = s.selected_trim().map(|t| t.start).unwrap_or(0.0);
                            }
                        }
                    }
                    render_all(&st);
                }
                "set-preview-mode" => {
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        s.preview_mode = if value == "result" {
                            PreviewMode::Result
                        } else {
                            PreviewMode::Source
                        };
                        s.crop_editing = false;
                    }
                    render_preview_full(&st);
                }
                "toggle-play" => toggle_playback(&st),
                "set-in" => {
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        if let Some(clip) = s.selected_clip().cloned() {
                            let trim = s.selected_trim().unwrap_or(TrimRange {
                                start: 0.0,
                                end: clip.duration,
                            });
                            let next = s.current_time.clamp(0.0, (trim.end - MIN_TRIM_GAP).max(0.0));
                            s.trims.insert(clip.id, TrimRange { start: next, end: trim.end });
                            s.current_time = next;
                            if s.preview_mode == PreviewMode::Result {
                                s.preview_mode = PreviewMode::Source;
                            }
                        }
                    }
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "set-out" => {
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        if let Some(clip) = s.selected_clip().cloned() {
                            let trim = s.selected_trim().unwrap_or(TrimRange {
                                start: 0.0,
                                end: clip.duration,
                            });
                            let next = s
                                .current_time
                                .clamp((trim.start + MIN_TRIM_GAP).min(clip.duration), clip.duration);
                            s.trims.insert(clip.id, TrimRange { start: trim.start, end: next });
                            s.current_time = next;
                            if s.preview_mode == PreviewMode::Result {
                                s.preview_mode = PreviewMode::Source;
                            }
                        }
                    }
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "reset-trim" => {
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        if let Some(clip) = s.selected_clip().cloned() {
                            s.trims.insert(
                                clip.id,
                                TrimRange {
                                    start: 0.0,
                                    end: clip.duration,
                                },
                            );
                            s.current_time = 0.0;
                        }
                    }
                    seek_to(&st, 0.0);
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "toggle-crop" => {
                    pause_playback(&st);
                    {
                        let mut s = st.borrow_mut();
                        if s.selected_clip().is_some() && s.job.is_none() {
                            s.crop_editing = !s.crop_editing;
                        }
                    }
                    render_preview_full(&st);
                }
                "done-crop" => {
                    st.borrow_mut().crop_editing = false;
                    render_preview_full(&st);
                }
                "reset-crop" => {
                    {
                        let mut s = st.borrow_mut();
                        if let Some(id) = s.selected_id.clone() {
                            s.crops.remove(&id);
                        }
                        s.crop_aspect = CropAspect::Free;
                    }
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "set-crop-aspect" => {
                    let aspect = CropAspect::from_id(&value);
                    {
                        let mut s = st.borrow_mut();
                        s.crop_aspect = aspect;
                        if let Some(clip) = s.selected_clip().cloned() {
                            let sw = clip.width.max(2) as f64;
                            let sh = clip.height.max(2) as f64;
                            if aspect == CropAspect::Source {
                                s.crops.remove(&clip.id);
                            } else if let Some(ratio) = aspect.ratio(sw, sh) {
                                let cur = s.crops.get(&clip.id).copied().unwrap_or(CropRect::FULL);
                                let cx = (cur.x + cur.width / 2.0) * sw;
                                let cy = (cur.y + cur.height / 2.0) * sh;
                                let mut w = cur.width * sw;
                                let mut h = w / ratio;
                                if h > cur.height * sh {
                                    h = cur.height * sh;
                                    w = h * ratio;
                                }
                                let next = if w < MIN_CROP_PX * 2.0 || h < MIN_CROP_PX * 2.0 {
                                    centered_crop(ratio, sw, sh)
                                } else {
                                    let x = (cx - w / 2.0).clamp(0.0, (sw - w).max(0.0));
                                    let y = (cy - h / 2.0).clamp(0.0, (sh - h).max(0.0));
                                    CropRect {
                                        x: x / sw,
                                        y: y / sh,
                                        width: w / sw,
                                        height: h / sh,
                                    }
                                };
                                if next.is_active() {
                                    s.crops.insert(clip.id, next);
                                } else {
                                    s.crops.remove(&clip.id);
                                }
                            }
                        }
                    }
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "set-playback" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.playback = PlaybackMode::from_str(&value);
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "toggle-loop" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.loop_forever = !s.settings.loop_forever;
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "set-width" => {
                    let w: u32 = value.parse().unwrap_or(0).clamp(0, 1600);
                    {
                        let mut s = st.borrow_mut();
                        s.settings.width = w;
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "set-quality" => {
                    let preset = QualityPreset::from_str(&value);
                    if preset == QualityPreset::Custom {
                        // Custom is a state, not a preset: open Advanced to fine-tune.
                        if let Some(sec) = by_id("gs-sec-advanced") {
                            let _ = sec.set_attribute("open", "");
                            sec.scroll_into_view();
                        }
                        return;
                    }
                    {
                        let mut s = st.borrow_mut();
                        preset.apply(&mut s.settings);
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    if let Some(inp) = by_id("gs-in-fps").and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
                        inp.set_value(&st.borrow().settings.fps.to_string());
                    }
                    if let Some(inp) = by_id("gs-in-colors").and_then(|e| e.dyn_into::<HtmlInputElement>().ok()) {
                        inp.set_value(&st.borrow().settings.colors.to_string());
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    render_preview_full(&st);
                }
                "set-dither" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.dither = DitherMode::from_str(&value);
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                }
                "set-caption-model" => {
                    st.borrow_mut().settings.caption_model = CaptionModel::from_str(&value);
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                }
                "generate-captions" => start_captioning(st.clone()),
                "clear-captions" => {
                    {
                        let mut s = st.borrow_mut();
                        if let Some(id) = s.selected_id.clone() {
                            s.captions.remove(&id);
                            s.captions_rev += 1;
                        }
                    }
                    sync_inspector(&st.borrow());
                    sync_caption_live(&st.borrow());
                }
                "toggle-burn-captions" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.burn_captions = !s.settings.burn_captions;
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    sync_caption_live(&st.borrow());
                }
                "seek-caption" => {
                    if let Ok(t) = value.parse::<f64>() {
                        pause_playback(&st);
                        seek_to(&st, t + 0.01);
                    }
                }
                "toggle-optimize" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.optimize = !s.settings.optimize;
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                }
                "set-title-pos" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.title_position = TitlePosition::from_str(&value);
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    sync_stage_overlays(&st.borrow());
                }
                "set-typeface" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.typeface = Typeface::from_str(&value);
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    sync_stage_overlays(&st.borrow());
                }
                "set-text-style" => {
                    {
                        let mut s = st.borrow_mut();
                        s.settings.text_style = TextStyle::from_str(&value);
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                        }
                    }
                    persist_settings(&st);
                    sync_inspector(&st.borrow());
                    sync_stage_overlays(&st.borrow());
                }
                "export-gif" => start_export(st.clone()),
                "cancel-export" => cancel_export(&st),
                "download-result" => {
                    let s = st.borrow();
                    if let Some(res) = s.selected_result() {
                        if let Err(err) = media::trigger_download(&res.blob_url, &res.file_name) {
                            drop(s);
                            push_toast(&st, ToastKind::Error, "Couldn't download GIF", Some(err));
                        }
                    }
                }
                "open-result" => {
                    let s = st.borrow();
                    if let Some(res) = s.selected_result() {
                        media::open_in_new_tab(&res.blob_url);
                    }
                }
                "dismiss-toast" => {
                    if let Ok(id) = value.parse::<u64>() {
                        st.borrow_mut().toasts.retain(|t| t.id != id);
                        render_toasts(&st.borrow());
                    }
                }
                _ => {}
            }
        }) as Box<dyn FnMut(Event)>);
        let _ = shell.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    // 3. Inspector input listeners (sliders, width, title, credit)
    if let Some(insp) = by_id("gs-inspector") {
        let st = state.clone();
        let cb = Closure::wrap(Box::new(move |ev: Event| {
            let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };
            let id = target.id();
            let mut switched_mode = false;
            match id.as_str() {
                "gs-in-width" => {
                    if let Ok(inp) = target.dyn_into::<HtmlInputElement>() {
                        let raw = inp.value();
                        let val = if raw.trim().is_empty() {
                            0
                        } else {
                            raw.trim().parse::<u32>().unwrap_or(0).clamp(0, 1600)
                        };
                        let mut s = st.borrow_mut();
                        s.settings.width = val;
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                            switched_mode = true;
                        }
                    }
                }
                "gs-in-fps" => {
                    if let Ok(inp) = target.dyn_into::<HtmlInputElement>() {
                        if let Ok(v) = inp.value().parse::<u32>() {
                            let mut s = st.borrow_mut();
                            s.settings.fps = v.clamp(5, 30);
                            if s.preview_mode == PreviewMode::Result {
                                s.preview_mode = PreviewMode::Source;
                                switched_mode = true;
                            }
                        }
                    }
                }
                "gs-in-colors" => {
                    if let Ok(inp) = target.dyn_into::<HtmlInputElement>() {
                        if let Ok(v) = inp.value().parse::<u32>() {
                            let mut s = st.borrow_mut();
                            s.settings.colors = v.clamp(8, 256);
                            if s.preview_mode == PreviewMode::Result {
                                s.preview_mode = PreviewMode::Source;
                                switched_mode = true;
                            }
                        }
                    }
                }
                "gs-in-textscale" => {
                    if let Ok(inp) = target.dyn_into::<HtmlInputElement>() {
                        if let Ok(v) = inp.value().parse::<u32>() {
                            let mut s = st.borrow_mut();
                            s.settings.text_scale = v.clamp(50, 160);
                            if s.preview_mode == PreviewMode::Result {
                                s.preview_mode = PreviewMode::Source;
                                switched_mode = true;
                            }
                        }
                    }
                }
                "gs-in-caplang" => {
                    if let Some(v) = js_sys::Reflect::get(&target, &"value".into()).ok().and_then(|v| v.as_string()) {
                        st.borrow_mut().settings.caption_language = v;
                    }
                }
                cap if cap.starts_with("gs-cap-") => {
                    if let (Ok(i), Ok(inp)) = (
                        cap["gs-cap-".len()..].parse::<usize>(),
                        target.dyn_into::<HtmlInputElement>(),
                    ) {
                        let mut s = st.borrow_mut();
                        if let Some(id) = s.selected_id.clone() {
                            if let Some(seg) = s.captions.get_mut(&id).and_then(|v| v.get_mut(i)) {
                                seg.text = inp.value().chars().take(200).collect();
                            }
                        }
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                            switched_mode = true;
                        }
                    }
                    if !switched_mode {
                        sync_caption_live(&st.borrow());
                        return;
                    }
                }
                "gs-in-title" => {
                    if let Ok(ta) = target.dyn_into::<HtmlTextAreaElement>() {
                        let mut s = st.borrow_mut();
                        s.settings.title_text = ta.value().chars().take(160).collect();
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                            switched_mode = true;
                        }
                    }
                }
                "gs-in-credit" => {
                    if let Ok(inp) = target.dyn_into::<HtmlInputElement>() {
                        let mut s = st.borrow_mut();
                        s.settings.credit_text = inp.value().chars().take(160).collect();
                        if s.preview_mode == PreviewMode::Result {
                            s.preview_mode = PreviewMode::Source;
                            switched_mode = true;
                        }
                    }
                }
                _ => return,
            }

            persist_settings(&st);
            sync_inspector(&st.borrow());
            if switched_mode {
                render_preview_full(&st);
            } else {
                sync_stage_overlays(&st.borrow());
                // Also update preview head spec for width/fps
                if id == "gs-in-width" || id == "gs-in-fps" {
                    render_preview_full(&st);
                }
            }
        }) as Box<dyn FnMut(Event)>);
        let _ = insp.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref());
        // Remember which sections are open. `toggle` doesn't bubble, so listen in capture.
        let on_toggle = Closure::wrap(Box::new(move |_ev: Event| {
            let open: Vec<String> = ["gs-sec-quality", "gs-sec-text", "gs-sec-captions", "gs-sec-advanced"]
                .iter()
                .filter(|id| by_id(id).map(|e| e.has_attribute("open")).unwrap_or(false))
                .map(|id| id.to_string())
                .collect();
            settings::save_open_sections(&open);
        }) as Box<dyn FnMut(Event)>);
        let _ = insp.add_event_listener_with_callback_and_bool("toggle", on_toggle.as_ref().unchecked_ref(), true);
        on_toggle.forget();
        // Leaving the width field snaps it to the width that will really be exported.
        let st_blur = state.clone();
        let on_blur = Closure::wrap(Box::new(move |ev: Event| {
            let is_width = ev
                .target()
                .and_then(|t| t.dyn_into::<Element>().ok())
                .map(|e| e.id() == "gs-in-width")
                .unwrap_or(false);
            if is_width {
                sync_inspector(&st_blur.borrow());
            }
        }) as Box<dyn FnMut(Event)>);
        let _ = insp.add_event_listener_with_callback("focusout", on_blur.as_ref().unchecked_ref());
        on_blur.forget();
        cb.forget();
    }

    // 4. Pointer drag handlers for Timeline & CropEditor
    if let Some(pane) = by_id("gs-preview") {
        let st_down = state.clone();
        let on_down = Closure::wrap(Box::new(move |ev: PointerEvent| {
            if ev.button() != 0 {
                return;
            }
            let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                return;
            };

            // Check Crop editor drag first
            if let Ok(Some(crop_target)) = target.closest("[data-crop]") {
                let handle = crop_target.get_attribute("data-crop").unwrap_or_default();
                let maybe_rect = {
                    let s = st_down.borrow();
                    s.selected_clip().map(|c| {
                        let cr = s.selected_crop().unwrap_or(CropRect::FULL);
                        PixelRect {
                            x: cr.x * c.width as f64,
                            y: cr.y * c.height as f64,
                            w: cr.width * c.width as f64,
                            h: cr.height * c.height as f64,
                        }
                    })
                };
                if let Some(start_rect) = maybe_rect {
                    ev.prevent_default();
                    ev.stop_propagation();
                    st_down.borrow_mut().active_drag = Some(ActiveDrag::Crop {
                        handle,
                        start_x: ev.client_x() as f64,
                        start_y: ev.client_y() as f64,
                        start_rect,
                    });
                }
                return;
            }

            // Check Timeline drag
            if let Ok(Some(_tl)) = target.closest("#gs-timeline") {
                ev.prevent_default();
                pause_playback(&st_down);
                let kind = match target
                    .closest("[data-handle]")
                    .ok()
                    .flatten()
                    .and_then(|h| h.get_attribute("data-handle"))
                    .as_deref()
                {
                    Some("start") => TimelineDragKind::Start,
                    Some("end") => TimelineDragKind::End,
                    _ => TimelineDragKind::Seek,
                };
                st_down.borrow_mut().active_drag = Some(ActiveDrag::Timeline { kind });
                apply_timeline_pointer(&st_down, kind, ev.client_x() as f64);
            }
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ = pane.add_event_listener_with_callback("pointerdown", on_down.as_ref().unchecked_ref());
        on_down.forget();
    }

    // Window pointermove & pointerup for smooth dragging even outside bounds
    {
        let st_move = state.clone();
        let on_move = Closure::wrap(Box::new(move |ev: PointerEvent| {
            let drag = st_move.borrow().active_drag.clone();
            let Some(drag) = drag else {
                return;
            };
            match drag {
                ActiveDrag::Timeline { kind } => {
                    apply_timeline_pointer(&st_move, kind, ev.client_x() as f64);
                }
                ActiveDrag::Crop {
                    handle,
                    start_x,
                    start_y,
                    start_rect,
                } => {
                    let Some(editor) = by_id("gs-crop-editor") else {
                        return;
                    };
                    let bounds = editor.get_bounding_client_rect();
                    if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
                        return;
                    }
                    {
                        let mut s = st_move.borrow_mut();
                        let Some(clip) = s.selected_clip().cloned() else {
                            return;
                        };
                        let sw = clip.width.max(2) as f64;
                        let sh = clip.height.max(2) as f64;
                        let dx = (ev.client_x() as f64 - start_x) / bounds.width() * sw;
                        let dy = (ev.client_y() as f64 - start_y) / bounds.height() * sh;
                        let ratio = s.crop_aspect.ratio(sw, sh);
                        let next_px = drag_crop(start_rect, &handle, dx, dy, sw, sh, ratio);
                        let next = CropRect {
                            x: next_px.x / sw,
                            y: next_px.y / sh,
                            width: next_px.w / sw,
                            height: next_px.h / sh,
                        };
                        if next.is_active() {
                            s.crops.insert(clip.id, next);
                        } else {
                            s.crops.remove(&clip.id);
                        }
                    }
                    sync_inspector(&st_move.borrow());
                    sync_stage_overlays(&st_move.borrow());
                }
            }
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ = window.add_event_listener_with_callback("pointermove", on_move.as_ref().unchecked_ref());
        on_move.forget();

        let st_up = state.clone();
        let on_up = Closure::wrap(Box::new(move |_ev: PointerEvent| {
            let had_drag = st_up.borrow_mut().active_drag.take().is_some();
            if had_drag {
                sync_inspector(&st_up.borrow());
                render_preview_full(&st_up);
            }
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ = window.add_event_listener_with_callback("pointerup", on_up.as_ref().unchecked_ref());
        let _ = window.add_event_listener_with_callback("pointercancel", on_up.as_ref().unchecked_ref());
        on_up.forget();
    }

    // 5. Window drag-and-drop for importing files anywhere
    {
        let st_enter = state.clone();
        let on_enter = Closure::wrap(Box::new(move |ev: DragEvent| {
            ev.prevent_default();
            let mut s = st_enter.borrow_mut();
            s.drop_depth += 1;
            if let Some(el) = by_id("gs-drop") {
                let _ = el.class_list().remove_1("is-hidden");
            }
        }) as Box<dyn FnMut(DragEvent)>);
        let _ = window.add_event_listener_with_callback("dragenter", on_enter.as_ref().unchecked_ref());
        on_enter.forget();

        let on_over = Closure::wrap(Box::new(move |ev: DragEvent| {
            ev.prevent_default();
        }) as Box<dyn FnMut(DragEvent)>);
        let _ = window.add_event_listener_with_callback("dragover", on_over.as_ref().unchecked_ref());
        on_over.forget();

        let st_leave = state.clone();
        let on_leave = Closure::wrap(Box::new(move |ev: DragEvent| {
            ev.prevent_default();
            let mut s = st_leave.borrow_mut();
            s.drop_depth = (s.drop_depth - 1).max(0);
            if s.drop_depth == 0 {
                if let Some(el) = by_id("gs-drop") {
                    let _ = el.class_list().add_1("is-hidden");
                }
            }
        }) as Box<dyn FnMut(DragEvent)>);
        let _ = window.add_event_listener_with_callback("dragleave", on_leave.as_ref().unchecked_ref());
        on_leave.forget();

        let st_drop = state.clone();
        let on_drop = Closure::wrap(Box::new(move |ev: DragEvent| {
            ev.prevent_default();
            st_drop.borrow_mut().drop_depth = 0;
            if let Some(el) = by_id("gs-drop") {
                let _ = el.class_list().add_1("is-hidden");
            }
            if let Some(dt) = ev.data_transfer() {
                if let Some(list) = dt.files() {
                    let mut files = Vec::new();
                    for i in 0..list.length() {
                        if let Some(f) = list.item(i) {
                            files.push(f);
                        }
                    }
                    import_files_list(st_drop.clone(), files);
                }
            }
        }) as Box<dyn FnMut(DragEvent)>);
        let _ = window.add_event_listener_with_callback("drop", on_drop.as_ref().unchecked_ref());
        on_drop.forget();
    }

    // 6. Keyboard shortcuts
    {
        let st_key = state.clone();
        let on_key = Closure::wrap(Box::new(move |ev: KeyboardEvent| {
            let cmd = ev.meta_key() || ev.ctrl_key();
            let key = ev.key();

            if cmd && key.eq_ignore_ascii_case("o") {
                ev.prevent_default();
                if ev.shift_key() {
                    trigger_file_input("gs-input-folder");
                } else {
                    trigger_file_input("gs-input-video");
                }
                return;
            }
            if cmd && ev.shift_key() && key.eq_ignore_ascii_case("g") {
                ev.prevent_default();
                trigger_file_input("gs-input-gif");
                return;
            }
            if cmd && key == "Enter" {
                ev.prevent_default();
                start_export(st_key.clone());
                return;
            }
            if key == "Escape" && st_key.borrow().job.is_some() {
                ev.prevent_default();
                cancel_export(&st_key);
                return;
            }

            if cmd || ev.alt_key() {
                return;
            }

            // Ignore single-key shortcuts when typing in inputs/textareas/buttons
            if let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                if target
                    .closest("input, textarea, select, [contenteditable='true'], button, a")
                    .ok()
                    .flatten()
                    .is_some()
                {
                    return;
                }
            }

            let has_clip = st_key.borrow().selected_clip().is_some();
            let in_source = st_key.borrow().preview_mode == PreviewMode::Source;
            if !has_clip || !in_source {
                return;
            }

            let editing_crop = st_key.borrow().crop_editing;
            if editing_crop {
                if key == "Enter" || key == "Escape" {
                    ev.prevent_default();
                    st_key.borrow_mut().crop_editing = false;
                    render_preview_full(&st_key);
                    return;
                }
                let delta = match key.as_str() {
                    "ArrowLeft" => Some((-1.0, 0.0)),
                    "ArrowRight" => Some((1.0, 0.0)),
                    "ArrowUp" => Some((0.0, -1.0)),
                    "ArrowDown" => Some((0.0, 1.0)),
                    _ => None,
                };
                if let Some((dx, dy)) = delta {
                    ev.prevent_default();
                    let step = if ev.shift_key() { 10.0 } else { 1.0 };
                    {
                        let mut s = st_key.borrow_mut();
                        if let Some(clip) = s.selected_clip().cloned() {
                            let sw = clip.width.max(2) as f64;
                            let sh = clip.height.max(2) as f64;
                            let cr = s.selected_crop().unwrap_or(CropRect::FULL);
                            let px = PixelRect {
                                x: cr.x * sw,
                                y: cr.y * sh,
                                w: cr.width * sw,
                                h: cr.height * sh,
                            };
                            let next_px = drag_crop(px, "move", dx * step, dy * step, sw, sh, None);
                            let next = CropRect {
                                x: next_px.x / sw,
                                y: next_px.y / sh,
                                width: next_px.w / sw,
                                height: next_px.h / sh,
                            };
                            if next.is_active() {
                                s.crops.insert(clip.id, next);
                            }
                        }
                    }
                    sync_stage_overlays(&st_key.borrow());
                    return;
                }
            }

            if key.eq_ignore_ascii_case("c") && st_key.borrow().job.is_none() {
                ev.prevent_default();
                pause_playback(&st_key);
                {
                    let mut s = st_key.borrow_mut();
                    s.crop_editing = !s.crop_editing;
                }
                render_preview_full(&st_key);
            } else if ev.code() == "Space" {
                ev.prevent_default();
                toggle_playback(&st_key);
            } else if key.eq_ignore_ascii_case("i") {
                ev.prevent_default();
                pause_playback(&st_key);
                {
                    let mut s = st_key.borrow_mut();
                    if let Some(clip) = s.selected_clip().cloned() {
                        let trim = s.selected_trim().unwrap_or(TrimRange {
                            start: 0.0,
                            end: clip.duration,
                        });
                        let next = s.current_time.clamp(0.0, (trim.end - MIN_TRIM_GAP).max(0.0));
                        s.trims.insert(clip.id, TrimRange { start: next, end: trim.end });
                        s.current_time = next;
                    }
                }
                sync_inspector(&st_key.borrow());
                render_preview_full(&st_key);
            } else if key.eq_ignore_ascii_case("o") {
                ev.prevent_default();
                pause_playback(&st_key);
                {
                    let mut s = st_key.borrow_mut();
                    if let Some(clip) = s.selected_clip().cloned() {
                        let trim = s.selected_trim().unwrap_or(TrimRange {
                            start: 0.0,
                            end: clip.duration,
                        });
                        let next = s
                            .current_time
                            .clamp((trim.start + MIN_TRIM_GAP).min(clip.duration), clip.duration);
                        s.trims.insert(clip.id, TrimRange { start: trim.start, end: next });
                        s.current_time = next;
                    }
                }
                sync_inspector(&st_key.borrow());
                render_preview_full(&st_key);
            }
        }) as Box<dyn FnMut(KeyboardEvent)>);
        let _ = document.add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
        on_key.forget();
    }

    // 7. Window resize -> refit preview frame
    {
        let st_resize = state.clone();
        let on_resize = Closure::wrap(Box::new(move |_ev: Event| {
            let s = st_resize.borrow();
            sync_stage_layout(&s);
            sync_stage_overlays(&s);
        }) as Box<dyn FnMut(Event)>);
        let _ = window.add_event_listener_with_callback("resize", on_resize.as_ref().unchecked_ref());
        on_resize.forget();
    }
}

fn apply_timeline_pointer(state: &Rc<RefCell<AppState>>, kind: TimelineDragKind, client_x: f64) {
    let Some(track) = by_id("gs-timeline-track") else {
        return;
    };
    let rect = track.get_bounding_client_rect();
    if rect.width() <= 0.0 {
        return;
    }
    let ratio = ((client_x - rect.left()) / rect.width()).clamp(0.0, 1.0);

    let target_time = {
        let mut s = state.borrow_mut();
        let Some(clip) = s.selected_clip().cloned() else {
            return;
        };
        let dur = clip.duration;
        let trim = s.selected_trim().unwrap_or(TrimRange {
            start: 0.0,
            end: dur,
        });
        let time = ratio * dur;
        match kind {
            TimelineDragKind::Seek => time.clamp(trim.start, trim.end),
            TimelineDragKind::Start => {
                let next = time.clamp(0.0, (trim.end - MIN_TRIM_GAP).max(0.0));
                s.trims.insert(clip.id, TrimRange { start: next, end: trim.end });
                next
            }
            TimelineDragKind::End => {
                let next = time.clamp((trim.start + MIN_TRIM_GAP).min(dur), dur);
                s.trims.insert(clip.id, TrimRange { start: trim.start, end: next });
                next
            }
        }
    };

    seek_to(state, target_time);
    sync_inspector(&state.borrow());
}
