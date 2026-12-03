pub mod app;
pub mod gif_encoder;
pub mod icons;
pub mod media;
pub mod models;
pub mod settings;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    app::mount().map_err(|e| JsValue::from_str(&e))
}
