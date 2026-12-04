use crate::models::AppSettings;

const STORAGE_KEY: &str = "gifsmith_wasm_settings_v1";

pub fn load_settings() -> AppSettings {
    let Some(window) = web_sys::window() else {
        return AppSettings::default();
    };
    let Ok(Some(storage)) = window.local_storage() else {
        return AppSettings::default();
    };
    let Ok(Some(raw)) = storage.get_item(STORAGE_KEY) else {
        return AppSettings::default();
    };
    serde_json::from_str::<AppSettings>(&raw)
        .map(|s| s.normalized())
        .unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    let window = web_sys::window().ok_or_else(|| "Browser window unavailable.".to_string())?;
    let storage = window
        .local_storage()
        .map_err(|_| "localStorage is blocked.".to_string())?
        .ok_or_else(|| "localStorage is unavailable.".to_string())?;
    let json = serde_json::to_string(&settings.normalized())
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    storage
        .set_item(STORAGE_KEY, &json)
        .map_err(|_| "Couldn't write settings to localStorage.".to_string())
}

const SECTIONS_KEY: &str = "gifsmith_wasm_open_sections_v1";

/// Which inspector sections were open last session (None = never saved).
pub fn load_open_sections() -> Option<Vec<String>> {
    let storage = web_sys::window()?.local_storage().ok()??;
    let raw = storage.get_item(SECTIONS_KEY).ok()??;
    serde_json::from_str(&raw).ok()
}

pub fn save_open_sections(ids: &[String]) {
    if let Some(Ok(Some(storage))) = web_sys::window().map(|w| w.local_storage()) {
        if let Ok(json) = serde_json::to_string(ids) {
            let _ = storage.set_item(SECTIONS_KEY, &json);
        }
    }
}
