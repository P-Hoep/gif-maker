//! Keeps imported clips (IndexedDB) and their edits (localStorage) between sessions.
//! See `js/library.js`. Everything stays in this browser.

use crate::models::{CaptionSegment, CropRect, TrimRange};
use js_sys::{Array, Reflect};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen(module = "/js/library.js")]
extern "C" {
    #[wasm_bindgen(js_name = newClipKey)]
    pub fn new_clip_key() -> String;
    #[wasm_bindgen(catch, js_name = libraryPut)]
    async fn library_put(key: &str, file: &web_sys::File) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = libraryDelete)]
    async fn library_delete(key: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = libraryLoad)]
    async fn library_load() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = libraryStateGet)]
    fn library_state_get() -> String;
    #[wasm_bindgen(js_name = libraryStateSet)]
    fn library_state_set(json: &str);
}

fn js_err(e: JsValue) -> String {
    e.dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| e.as_string())
        .unwrap_or_else(|| "Storage error.".to_string())
}

pub async fn put(key: &str, file: &web_sys::File) -> Result<(), String> {
    library_put(key, file).await.map(|_| ()).map_err(js_err)
}

pub async fn delete(key: &str) {
    let _ = library_delete(key).await;
}

/// Stored clips as (key, file), in no particular order.
pub async fn load() -> Vec<(String, web_sys::File)> {
    let Ok(v) = library_load().await else {
        return Vec::new();
    };
    let arr: Array = v.unchecked_into();
    arr.iter()
        .filter_map(|row| {
            let key = Reflect::get(&row, &"key".into()).ok()?.as_string()?;
            let file = Reflect::get(&row, &"file".into()).ok()?.dyn_into::<web_sys::File>().ok()?;
            Some((key, file))
        })
        .collect()
}

/// Edits worth restoring for one clip.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ClipState {
    #[serde(default)]
    pub trim: Option<(f64, f64)>,
    #[serde(default)]
    pub crop: Option<[f64; 4]>,
    #[serde(default)]
    pub captions: Vec<CaptionSegment>,
}

impl ClipState {
    pub fn new(trim: Option<TrimRange>, crop: Option<CropRect>, captions: &[CaptionSegment]) -> Self {
        Self {
            trim: trim.map(|t| (t.start, t.end)),
            crop: crop.filter(|c| c.is_active()).map(|c| [c.x, c.y, c.width, c.height]),
            captions: captions.to_vec(),
        }
    }

    /// Trim clamped to the clip's duration (None if it no longer makes sense).
    pub fn trim_for(&self, duration: f64) -> Option<TrimRange> {
        let (s, e) = self.trim?;
        let start = s.clamp(0.0, duration);
        let end = e.clamp(0.0, duration);
        (end - start > 0.05).then_some(TrimRange { start, end })
    }

    pub fn crop_rect(&self) -> Option<CropRect> {
        let [x, y, width, height] = self.crop?;
        let ok = [x, y, width, height].iter().all(|v| v.is_finite())
            && width > 0.0
            && height > 0.0
            && x >= 0.0
            && y >= 0.0
            && x + width <= 1.0001
            && y + height <= 1.0001;
        ok.then_some(CropRect { x, y, width, height })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LibraryState {
    /// Clip keys in library order.
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub clips: HashMap<String, ClipState>,
}

impl LibraryState {
    pub fn load() -> Self {
        serde_json::from_str(&library_state_get()).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn save_json(json: &str) {
        library_state_set(json);
    }

    /// Sorts stored clips into the saved order; unknown keys go last.
    pub fn sort(&self, rows: &mut [(String, web_sys::File)]) {
        let rank = |k: &str| self.order.iter().position(|o| o == k).unwrap_or(usize::MAX);
        rows.sort_by_key(|(k, _)| rank(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_state_round_trips_and_validates() {
        let st = ClipState::new(
            Some(TrimRange { start: 1.0, end: 3.5 }),
            Some(CropRect { x: 0.1, y: 0.0, width: 0.5, height: 1.0 }),
            &[CaptionSegment { start: 1.0, end: 2.0, text: "hi".into() }],
        );
        let lib = LibraryState {
            order: vec!["a".into()],
            selected: Some("a".into()),
            clips: HashMap::from([("a".to_string(), st.clone())]),
        };
        let back: LibraryState = serde_json::from_str(&lib.to_json()).unwrap();
        assert_eq!(back, lib);
        assert_eq!(st.trim_for(10.0), Some(TrimRange { start: 1.0, end: 3.5 }));
        assert_eq!(st.trim_for(2.0), Some(TrimRange { start: 1.0, end: 2.0 }));
        assert_eq!(st.trim_for(0.5), None);
        assert!(st.crop_rect().is_some());
        let bad = ClipState { crop: Some([0.8, 0.0, 0.5, 1.0]), ..Default::default() };
        assert!(bad.crop_rect().is_none());
        // Full-frame crops aren't stored.
        assert_eq!(ClipState::new(None, Some(CropRect::FULL), &[]).crop, None);
        // Garbage JSON falls back to an empty library.
        assert_eq!(serde_json::from_str::<LibraryState>("{}").unwrap(), LibraryState::default());
    }
}
