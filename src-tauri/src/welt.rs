//! Befehle der Oberfläche für Karte und Kugel. Die Arbeit macht `nova_core::welt`.

use crate::AppState;
use nova_core::welt;
use serde_json::Value;
use tauri::State;

#[tauri::command]
pub async fn ort_finden(name: String) -> Result<welt::Ort, String> {
    welt::ort_finden(&name).await
}

#[tauri::command]
pub async fn wetter_karte(region: Option<String>) -> Result<Value, String> {
    welt::wetter_karte(region.as_deref().unwrap_or("deutschland")).await
}

#[tauri::command]
pub async fn route(von: String, nach: String, modus: Option<String>) -> Result<welt::Weg, String> {
    welt::route(&von, &nach, modus.as_deref().unwrap_or("auto")).await
}

#[tauri::command]
pub async fn flugzeuge(lat: f64, lon: f64) -> Result<Vec<welt::Flugzeug>, String> {
    welt::flugzeuge(lat, lon).await
}

#[tauri::command]
pub async fn flug_track(kennung: String, zeit: Option<String>) -> Result<welt::Flugbahn, String> {
    welt::flug_track(&kennung, zeit.as_deref()).await
}

#[tauri::command]
pub async fn satelliten() -> Result<Vec<welt::Satellit>, String> {
    welt::satelliten().await
}

#[tauri::command]
pub async fn raketen() -> Result<Vec<Value>, String> {
    welt::raketen().await
}

/// Schiffe brauchen den kostenlosen aisstream-Schlüssel aus den Einstellungen.
#[tauri::command]
pub async fn schiffe(state: State<'_, AppState>, lat: f64, lon: f64) -> Result<Vec<welt::Schiff>, String> {
    let key = state.settings().extra.get("aisstream_key").and_then(Value::as_str).unwrap_or("").to_string();
    welt::schiffe(&key, lat, lon).await
}
