use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoAsset {
    pub path: String,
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
    /// The original GIF this clip was converted from, so exports can default
    /// to its name and folder instead of the temporary working copy.
    pub origin_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportOutcome {
    pub videos: Vec<VideoAsset>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsStatus {
    pub available: bool,
    pub version: Option<String>,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    Forward,
    Reverse,
    Boomerang,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DitherMode {
    Sierra,
    Bayer,
    None,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TitlePosition {
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TextStyle {
    Shadow,
    Scrim,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Typeface {
    Sans,
    Serif,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    pub output_dir: Option<String>,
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
            output_dir: None,
        }
    }
}

/// A crop region in normalized (0–1) coordinates of the displayed
/// (rotation-corrected) source frame.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A crop resolved to whole source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl CropRect {
    /// Converts to pixels for a `width`×`height` source. Returns `None` when
    /// the crop is invalid or covers (effectively) the whole frame.
    pub fn to_pixels(&self, width: u32, height: u32) -> Option<PixelCrop> {
        let values = [self.x, self.y, self.width, self.height];
        if values.iter().any(|value| !value.is_finite()) || width < 2 || height < 2 {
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

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub job_id: String,
    pub input_path: String,
    #[serde(default)]
    pub trim_start: f64,
    #[serde(default)]
    pub trim_end: Option<f64>,
    /// Optional crop, applied before scaling.
    #[serde(default)]
    pub crop: Option<CropRect>,
    /// The source GIF for clips converted from a GIF. Used only to name and
    /// place the exported file.
    #[serde(default)]
    pub origin_path: Option<String>,
    pub settings: AppSettings,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgress {
    pub job_id: String,
    pub stage: String,
    pub percent: Option<f64>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub output_path: String,
    pub file_name: String,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub frame_count: u32,
}

/// The internal result of `ffprobe`. Dimensions are already rotation-corrected.
#[derive(Debug, Clone)]
pub struct VideoMeta {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub codec: String,
    pub file_size: u64,
}

impl AppSettings {
    pub fn normalized(&self) -> AppSettings {
        let mut s = self.clone();
        s.width = s.width.clamp(0, 1600);
        s.fps = s.fps.clamp(5, 30);
        s.colors = s.colors.clamp(8, 256);
        s.text_scale = s.text_scale.clamp(50, 160);
        s.title_text = limit_chars(s.title_text.trim(), 160);
        s.credit_text = limit_chars(s.credit_text.trim(), 160);
        s.output_dir = s
            .output_dir
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(ToOwned::to_owned);
        s
    }
}

fn limit_chars(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}
