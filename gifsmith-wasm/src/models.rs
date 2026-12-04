use serde::{Deserialize, Serialize};

pub const MIN_TRIM_GAP: f64 = 0.1;
pub const MIN_CROP_PX: f64 = 16.0;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    Forward,
    Reverse,
    Boomerang,
}

impl PlaybackMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Forward => "Forward",
            Self::Reverse => "Reverse",
            Self::Boomerang => "Boomerang",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Reverse => "reverse",
            Self::Boomerang => "boomerang",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "reverse" => Self::Reverse,
            "boomerang" => Self::Boomerang,
            _ => Self::Forward,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DitherMode {
    Sierra,
    Bayer,
    None,
}

impl DitherMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sierra => "sierra",
            Self::Bayer => "bayer",
            Self::None => "none",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "bayer" => Self::Bayer,
            "none" => Self::None,
            _ => Self::Sierra,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TitlePosition {
    Top,
    Bottom,
}

impl TitlePosition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "bottom" => Self::Bottom,
            _ => Self::Top,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TextStyle {
    Shadow,
    Scrim,
}

impl TextStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shadow => "shadow",
            Self::Scrim => "scrim",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "scrim" => Self::Scrim,
            _ => Self::Shadow,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Typeface {
    Sans,
    Serif,
}

impl Typeface {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sans => "sans",
            Self::Serif => "serif",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "serif" => Self::Serif,
            _ => Self::Sans,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropAspect {
    Free,
    Source,
    Square,
    FourFive,
    SixteenNine,
    NineSixteen,
}

impl CropAspect {
    pub const ALL: [CropAspect; 6] = [
        Self::Free,
        Self::Source,
        Self::Square,
        Self::FourFive,
        Self::SixteenNine,
        Self::NineSixteen,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Source => "source",
            Self::Square => "1:1",
            Self::FourFive => "4:5",
            Self::SixteenNine => "16:9",
            Self::NineSixteen => "9:16",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Source => "Original",
            Self::Square => "1:1",
            Self::FourFive => "4:5",
            Self::SixteenNine => "16:9",
            Self::NineSixteen => "9:16",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "source" => Self::Source,
            "1:1" => Self::Square,
            "4:5" => Self::FourFive,
            "16:9" => Self::SixteenNine,
            "9:16" => Self::NineSixteen,
            _ => Self::Free,
        }
    }

    pub fn ratio(self, source_width: f64, source_height: f64) -> Option<f64> {
        match self {
            Self::Free => None,
            Self::Source => Some(source_width / source_height.max(1.0)),
            Self::Square => Some(1.0),
            Self::FourFive => Some(4.0 / 5.0),
            Self::SixteenNine => Some(16.0 / 9.0),
            Self::NineSixteen => Some(9.0 / 16.0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub playback: PlaybackMode,
    pub width: u32,
    pub fps: u32,
    pub colors: u32,
    pub dither: DitherMode,
    pub loop_forever: bool,
    pub optimize: bool,
    pub title_text: String,
    pub credit_text: String,
    pub title_position: TitlePosition,
    pub text_style: TextStyle,
    pub typeface: Typeface,
    pub text_scale: u32,
    /// Burn generated captions into exported GIFs.
    pub burn_captions: bool,
    pub caption_model: CaptionModel,
    /// Whisper language code ("en", "de", …). transformers.js doesn't auto-detect.
    pub caption_language: String,
}

/// Languages offered for captions (Whisper codes and display names).
pub const CAPTION_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("tr", "Turkish"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("ar", "Arabic"),
    ("hi", "Hindi"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
];

/// Whisper checkpoint used for auto-captions (ONNX, run in the browser).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CaptionModel {
    #[default]
    Tiny,
    Base,
}

impl CaptionModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tiny => "tiny",
            Self::Base => "base",
        }
    }
    pub fn from_str(v: &str) -> Self {
        if v == "base" {
            Self::Base
        } else {
            Self::Tiny
        }
    }
    pub fn repo(self) -> &'static str {
        match self {
            Self::Tiny => "onnx-community/whisper-tiny",
            Self::Base => "onnx-community/whisper-base",
        }
    }
}

/// One timed caption, in clip time (seconds).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CaptionSegment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// The caption visible at time `t` (later segments win where they overlap).
pub fn caption_at(segments: &[CaptionSegment], t: f64) -> Option<(usize, &CaptionSegment)> {
    segments
        .iter()
        .enumerate()
        .rev()
        .find(|(_, s)| t >= s.start && t < s.end && !s.text.trim().is_empty())
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            playback: PlaybackMode::Forward,
            width: 640,
            fps: 15,
            colors: 160,
            dither: DitherMode::Sierra,
            loop_forever: true,
            optimize: true,
            title_text: String::new(),
            credit_text: String::new(),
            title_position: TitlePosition::Top,
            text_style: TextStyle::Shadow,
            typeface: Typeface::Sans,
            text_scale: 100,
            burn_captions: true,
            caption_model: CaptionModel::Tiny,
            caption_language: "en".to_string(),
        }
    }
}

impl AppSettings {
    pub fn normalized(&self) -> Self {
        let mut s = self.clone();
        s.width = s.width.clamp(0, 1600);
        s.fps = s.fps.clamp(5, 30);
        s.colors = s.colors.clamp(8, 256);
        s.text_scale = s.text_scale.clamp(50, 160);
        s.title_text = limit_chars(&s.title_text, 160);
        s.credit_text = limit_chars(&s.credit_text, 160);
        if !CAPTION_LANGUAGES.iter().any(|(c, _)| *c == s.caption_language) {
            s.caption_language = "en".to_string();
        }
        s
    }
}

fn limit_chars(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrimRange {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl CropRect {
    pub const FULL: CropRect = CropRect {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    pub fn is_active(&self) -> bool {
        self.x > 0.0005 || self.y > 0.0005 || self.width < 0.9995 || self.height < 0.9995
    }

    pub fn to_pixels(&self, width: u32, height: u32) -> Option<PixelCrop> {
        let values = [self.x, self.y, self.width, self.height];
        if values.iter().any(|v| !v.is_finite()) || width < 2 || height < 2 {
            return None;
        }
        let w = width as f64;
        let h = height as f64;
        let crop_w = ((self.width.clamp(0.0, 1.0) * w).round() as u32).clamp(2, width);
        let crop_h = ((self.height.clamp(0.0, 1.0) * h).round() as u32).clamp(2, height);
        let x = ((self.x.clamp(0.0, 1.0) * w).round() as u32).min(width - crop_w);
        let y = ((self.y.clamp(0.0, 1.0) * h).round() as u32).min(height - crop_h);
        if crop_w == width && crop_h == height {
            return None;
        }
        Some(PixelCrop {
            x,
            y,
            width: crop_w,
            height: crop_h,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub fn centered_crop(ratio: f64, source_width: f64, source_height: f64) -> CropRect {
    let mut width = source_width;
    let mut height = width / ratio;
    if height > source_height {
        height = source_height;
        width = height * ratio;
    }
    let w = width / source_width;
    let h = height / source_height;
    CropRect {
        x: (1.0 - w) / 2.0,
        y: (1.0 - h) / 2.0,
        width: w,
        height: h,
    }
}

pub fn drag_crop(
    start: PixelRect,
    handle: &str,
    dx: f64,
    dy: f64,
    total_w: f64,
    total_h: f64,
    ratio: Option<f64>,
) -> PixelRect {
    let min = MIN_CROP_PX.min(total_w).min(total_h);
    if handle == "move" {
        return PixelRect {
            x: (start.x + dx).clamp(0.0, (total_w - start.w).max(0.0)),
            y: (start.y + dy).clamp(0.0, (total_h - start.h).max(0.0)),
            w: start.w,
            h: start.h,
        };
    }

    let left = start.x;
    let top = start.y;
    let right = start.x + start.w;
    let bottom = start.y + start.h;
    let moves_w = handle.contains('w');
    let moves_e = handle.contains('e');
    let moves_n = handle.contains('n');
    let moves_s = handle.contains('s');

    let mut x0 = if moves_w {
        (left + dx).clamp(0.0, (right - min).max(0.0))
    } else {
        left
    };
    let mut x1 = if moves_e {
        (right + dx).clamp((left + min).min(total_w), total_w)
    } else {
        right
    };
    let mut y0 = if moves_n {
        (top + dy).clamp(0.0, (bottom - min).max(0.0))
    } else {
        top
    };
    let mut y1 = if moves_s {
        (bottom + dy).clamp((top + min).min(total_h), total_h)
    } else {
        bottom
    };

    let Some(r) = ratio else {
        return PixelRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        };
    };

    let horizontal = moves_w || moves_e;
    let vertical = moves_n || moves_s;
    let center_x = (left + right) / 2.0;
    let center_y = (top + bottom) / 2.0;

    let room_w = if moves_w {
        right
    } else if moves_e {
        total_w - left
    } else {
        center_x.min(total_w - center_x) * 2.0
    };
    let room_h = if moves_n {
        bottom
    } else if moves_s {
        total_h - top
    } else {
        center_y.min(total_h - center_y) * 2.0
    };

    let mut w = if horizontal && vertical {
        let want_w = x1 - x0;
        let want_h = y1 - y0;
        if want_w / start.w.max(1.0) >= want_h / start.h.max(1.0) {
            want_w
        } else {
            want_h * r
        }
    } else if horizontal {
        x1 - x0
    } else {
        (y1 - y0) * r
    };

    let min_w = min.max(min * r);
    let max_w = room_w.min(room_h * r);
    w = w.clamp(min_w.min(max_w), max_w);
    let h = w / r;

    x0 = if moves_w {
        right - w
    } else if moves_e {
        left
    } else {
        center_x - w / 2.0
    };
    x1 = x0 + w;
    y0 = if moves_n {
        bottom - h
    } else if moves_s {
        top
    } else {
        center_y - h / 2.0
    };
    y1 = y0 + h;

    PixelRect {
        x: x0.clamp(0.0, (total_w - w).max(0.0)),
        y: y0.clamp(0.0, (total_h - h).max(0.0)),
        w: x1 - x0,
        h: y1 - y0,
    }
}

#[derive(Debug, Clone)]
pub struct DecodedGifFrame {
    pub rgba: Vec<u8>,
    pub delay_cs: u16,
    pub start_time: f64,
    pub end_time: f64,
}

#[derive(Debug, Clone)]
pub enum MediaSource {
    Video {
        object_url: String,
    },
    Gif {
        frames: Vec<DecodedGifFrame>,
    },
}

#[derive(Debug, Clone)]
pub struct ClipAsset {
    pub id: String,
    pub name: String,
    pub file_name: String,
    pub extension: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub codec: String,
    pub file_size: u64,
    pub thumbnail: Option<String>,
    pub source: MediaSource,
}

#[derive(Debug, Clone)]
pub struct ExportResult {
    pub blob_url: String,
    pub file_name: String,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub frame_count: u32,
}

#[derive(Debug, Clone)]
pub struct ActiveJob {
    pub id: String,
    pub stage: String,
    pub percent: Option<f64>,
    pub message: String,
    pub cancelling: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMode {
    Source,
    Result,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    Idle,
    Saving,
    Saved,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Info,
}

impl ToastKind {
    pub fn class_name(self) -> &'static str {
        match self {
            Self::Success => "toast-success",
            Self::Error => "toast-error",
            Self::Info => "toast-info",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub id: u64,
    pub kind: ToastKind,
    pub title: String,
    pub detail: Option<String>,
}

pub fn cropped_source_size(width: u32, height: u32, crop: Option<CropRect>) -> (u32, u32) {
    let w = width.max(2);
    let h = height.max(2);
    match crop.and_then(|c| c.to_pixels(w, h)) {
        Some(p) => (p.width, p.height),
        None => (w, h),
    }
}

pub fn output_dimensions(
    source_width: u32,
    source_height: u32,
    settings: &AppSettings,
    crop: Option<CropRect>,
) -> (u32, u32) {
    let (cw, ch) = cropped_source_size(source_width, source_height, crop);
    let desired = if settings.width == 0 {
        cw
    } else {
        settings.width.min(cw)
    };
    let width = desired.clamp(2, 1600).min(cw).max(2);
    let height = ((width as f64 * ch as f64 / cw as f64).round().max(2.0)) as u32;
    (width, height.min(3200))
}

/// One-click quality presets. `Custom` is reported when the settings match none of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityPreset {
    Small,
    Balanced,
    High,
    Custom,
}

impl QualityPreset {
    pub const CHOICES: [QualityPreset; 3] = [Self::Small, Self::Balanced, Self::High];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Balanced => "balanced",
            Self::High => "high",
            Self::Custom => "custom",
        }
    }

    pub fn from_str(v: &str) -> Self {
        match v {
            "small" => Self::Small,
            "balanced" => Self::Balanced,
            "high" => Self::High,
            _ => Self::Custom,
        }
    }

    /// (width, fps, colors, dither) for a preset; None for Custom.
    pub fn values(self) -> Option<(u32, u32, u32, DitherMode)> {
        match self {
            Self::Small => Some((320, 10, 64, DitherMode::Bayer)),
            Self::Balanced => Some((640, 15, 160, DitherMode::Sierra)),
            Self::High => Some((960, 24, 256, DitherMode::Sierra)),
            Self::Custom => None,
        }
    }

    pub fn apply(self, settings: &mut AppSettings) {
        if let Some((w, fps, colors, dither)) = self.values() {
            settings.width = w;
            settings.fps = fps;
            settings.colors = colors;
            settings.dither = dither;
        }
    }

    pub fn detect(settings: &AppSettings) -> Self {
        Self::CHOICES
            .into_iter()
            .find(|p| {
                p.values().is_some_and(|(w, fps, colors, dither)| {
                    settings.width == w && settings.fps == fps && settings.colors == colors && settings.dither == dither
                })
            })
            .unwrap_or(Self::Custom)
    }
}

/// Rough GIF size before exporting: bytes per output pixel per frame, scaled by palette size,
/// dithering and frame-diff optimisation. Calibrated on real exports (busy footage lands near
/// 0.45 B/px at 160 colours with Sierra); `calibration` (actual ÷ estimate from the clip's last
/// export) corrects it per clip.
pub fn estimate_gif_bytes(width: u32, height: u32, frames: u32, settings: &AppSettings, calibration: f64) -> u64 {
    if width == 0 || height == 0 || frames == 0 {
        return 0;
    }
    let colour = ((settings.colors.max(2) as f64).log2() / 160f64.log2()).clamp(0.3, 1.2);
    let dither = match settings.dither {
        DitherMode::Sierra => 1.0,
        DitherMode::Bayer => 0.85,
        DitherMode::None => 0.7,
    };
    let optimise = if settings.optimize { 1.0 } else { 1.18 };
    let per_px = 0.36 * colour * dither * optimise * calibration.clamp(0.05, 20.0);
    (width as f64 * height as f64 * frames as f64 * per_px + 800.0) as u64
}

/// Share-size limits worth warning about (bytes, label).
pub const SIZE_LIMITS: [(u64, &str); 2] = [
    (10 * 1024 * 1024, "Discord’s 10 MB upload limit"),
    (15 * 1024 * 1024, "X’s 15 MB GIF limit"),
];

/// The largest limit an estimate exceeds, if any.
pub fn exceeded_limit(bytes: u64) -> Option<&'static str> {
    SIZE_LIMITS.iter().rev().find(|(limit, _)| bytes > *limit).map(|(_, l)| *l)
}

pub fn output_duration(trim: TrimRange, playback: PlaybackMode) -> f64 {
    let base = (trim.end - trim.start).max(0.0);
    if playback == PlaybackMode::Boomerang {
        base * 2.0
    } else {
        base
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 KB".to_string();
    }
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let formatted = if unit == 0 {
        format!("{:.0}", value)
    } else if value >= 10.0 {
        format!("{:.1}", value)
    } else {
        format!("{:.2}", value)
    };
    let trimmed = if formatted.contains('.') {
        formatted.trim_end_matches('0').trim_end_matches('.')
    } else {
        &formatted
    };
    format!("{} {}", trimmed, UNITS[unit])
}

pub fn format_duration(seconds: f64, tenths: bool) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return if tenths {
            "0:00.0".to_string()
        } else {
            "0:00".to_string()
        };
    }
    let total_tenths = (seconds * 10.0).round() as u64;
    let whole = total_tenths / 10;
    let tenth = total_tenths % 10;
    let hours = whole / 3600;
    let minutes = (whole % 3600) / 60;
    let secs = whole % 60;
    if hours > 0 {
        if tenths {
            format!("{hours}:{minutes:02}:{secs:02}.{tenth}")
        } else {
            format!("{hours}:{minutes:02}:{secs:02}")
        }
    } else if tenths {
        format!("{minutes}:{secs:02}.{tenth}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

pub fn format_dimensions(width: u32, height: u32) -> String {
    format!("{width} × {height}")
}

pub fn safe_stem(file_name: &str) -> String {
    let raw = match file_name.rfind('.') {
        Some(idx) if idx > 0 => &file_name[..idx],
        _ => file_name,
    };
    let cleaned: String = raw
        .chars()
        .map(|ch| match ch {
            '/' | '\\' | ':' | '\0' => '-',
            other => other,
        })
        .take(100)
        .collect();
    let trimmed = cleaned.trim_matches(|ch: char| ch.is_whitespace() || ch == '.');
    if trimmed.is_empty() {
        "clip".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn quality_presets_round_trip_and_detect_custom() {
        let mut s = AppSettings::default();
        assert_eq!(QualityPreset::detect(&s), QualityPreset::Balanced, "defaults are Balanced");
        for p in QualityPreset::CHOICES {
            p.apply(&mut s);
            assert_eq!(QualityPreset::detect(&s), p);
        }
        s.colors = 200;
        assert_eq!(QualityPreset::detect(&s), QualityPreset::Custom);
    }

    #[test]
    fn size_estimate_scales_with_settings() {
        let s = AppSettings::default();
        let base = estimate_gif_bytes(640, 360, 76, &s, 1.0);
        assert!(base > 3_000_000 && base < 9_000_000, "{base}");
        assert_eq!(estimate_gif_bytes(640, 360, 152, &s, 1.0) / 2 / 1000, base / 1000);
        let mut small = s.clone();
        QualityPreset::Small.apply(&mut small);
        assert!(estimate_gif_bytes(320, 180, 50, &small, 1.0) < base / 8);
        assert_eq!(estimate_gif_bytes(0, 360, 76, &s, 1.0), 0);
        // Calibration from a real export makes the estimate match it.
        let actual = 8_400_000u64;
        let cal = actual as f64 / base as f64;
        let again = estimate_gif_bytes(640, 360, 76, &s, cal);
        assert!((again as i64 - actual as i64).abs() < 2_000, "{again}");
    }

    #[test]
    fn size_limits() {
        assert_eq!(exceeded_limit(9 * 1024 * 1024), None);
        assert_eq!(exceeded_limit(11 * 1024 * 1024), Some(SIZE_LIMITS[0].1));
        assert_eq!(exceeded_limit(20 * 1024 * 1024), Some(SIZE_LIMITS[1].1));
    }


    #[test]
    fn caption_lookup_respects_bounds_and_blank_text() {
        let segs = vec![
            CaptionSegment { start: 0.0, end: 1.0, text: "one".into() },
            CaptionSegment { start: 1.0, end: 2.0, text: "  ".into() },
            CaptionSegment { start: 1.5, end: 3.0, text: "three".into() },
        ];
        assert_eq!(caption_at(&segs, 0.5).map(|c| c.0), Some(0));
        assert_eq!(caption_at(&segs, 1.0), None); // blank segment is skipped
        assert_eq!(caption_at(&segs, 1.6).map(|c| c.0), Some(2));
        assert_eq!(caption_at(&segs, 3.0), None); // end is exclusive
    }

    #[test]
    fn old_settings_json_gets_caption_defaults() {
        let s: AppSettings = serde_json::from_str(r#"{"width":480}"#).unwrap();
        assert!(s.burn_captions);
        assert_eq!(s.caption_model, CaptionModel::Tiny);
    }

    use super::*;

    #[test]
    fn crop_resolves_to_pixels() {
        assert_eq!(CropRect::FULL.to_pixels(480, 270), None);

        let half = CropRect {
            x: 0.5,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        };
        assert_eq!(
            half.to_pixels(480, 270),
            Some(PixelCrop {
                x: 240,
                y: 68,
                width: 240,
                height: 135,
            })
        );

        let wild = CropRect {
            x: 0.9,
            y: 0.9,
            width: 0.5,
            height: 0.5,
        };
        let px = wild.to_pixels(100, 100).expect("valid crop");
        assert!(px.x + px.width <= 100);
        assert!(px.y + px.height <= 100);
    }

    #[test]
    fn output_dimensions_follow_crop_and_source() {
        let mut settings = AppSettings::default();
        settings.width = 0;
        let crop = Some(CropRect {
            x: 0.25,
            y: 0.0,
            width: 0.5,
            height: 1.0,
        });
        assert_eq!(output_dimensions(480, 270, &settings, crop), (240, 270));

        settings.width = 320;
        assert_eq!(output_dimensions(480, 270, &settings, None), (320, 180));
    }

    #[test]
    fn formatting_helpers_match_expected() {
        assert_eq!(format_bytes(0), "0 KB");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_duration(4.8, true), "0:04.8");
        assert_eq!(format_duration(65.0, false), "1:05");
        assert_eq!(safe_stem("vacation.clip.mp4"), "vacation.clip");
    }
}
