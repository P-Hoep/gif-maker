pub mod app;
pub mod engine;
pub mod gif_encoder;
pub mod icons;
pub mod library;
pub mod media;
pub mod models;
pub mod mp4;
pub mod settings;

use gif_encoder::{encode_indexed_frame, quantize_frame, PaletteLut};
use models::DitherMode;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    // The same module is loaded by export workers, which have no window to mount into.
    if web_sys::window().is_none() {
        return Ok(());
    }
    app::mount().map_err(|e| JsValue::from_str(&e))
}

pub(crate) fn dither_from_u8(v: u8) -> DitherMode {
    match v {
        1 => DitherMode::Bayer,
        2 => DitherMode::None,
        _ => DitherMode::Sierra,
    }
}

pub(crate) fn dither_to_u8(d: DitherMode) -> u8 {
    match d {
        DitherMode::Sierra => 0,
        DitherMode::Bayer => 1,
        DitherMode::None => 2,
    }
}

/// Worker entry point: quantizes one RGBA frame to palette indices.
#[wasm_bindgen]
pub fn worker_quantize(
    rgba: &[u8],
    width: u32,
    height: u32,
    dither: u8,
    palette: Vec<u8>,
    color_count: u32,
    lut: Vec<u8>,
) -> Result<Vec<u8>, JsValue> {
    let lut = PaletteLut::from_parts(palette, color_count as usize, lut).map_err(|e| JsValue::from_str(&e))?;
    if rgba.len() != width as usize * height as usize * 4 {
        return Err(JsValue::from_str("Frame size doesn't match its dimensions."));
    }
    Ok(quantize_frame(
        rgba,
        width as usize,
        height as usize,
        &lut,
        dither_from_u8(dither),
    ))
}

/// Worker entry point: frame-diffs against `prev` (when given) and LZW-compresses one
/// indexed frame. Returns a serialized `EncodedFrame`.
#[wasm_bindgen]
pub fn worker_encode_frame(
    cur: &[u8],
    prev: Option<Vec<u8>>,
    width: u32,
    height: u32,
    transparent: i32,
) -> Vec<u8> {
    let transparent = (0..=255).contains(&transparent).then_some(transparent as u8);
    encode_indexed_frame(
        cur,
        prev.as_deref(),
        width as usize,
        height as usize,
        transparent,
    )
    .to_bytes()
}
