//! Das Finanz-Cockpit als eigenes Fenster in Nova. Die Daten verwaltet `nova_core::cockpit`.

use crate::AppState;
use base64::Engine;
use nova_core::cockpit;
use serde_json::Value;
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

#[tauri::command]
pub fn cockpit_lesen(state: State<'_, AppState>) -> Result<Value, String> {
    cockpit::lesen(&state.data_dir)
}

#[tauri::command]
pub fn cockpit_schreiben(app: tauri::AppHandle, state: State<'_, AppState>, op: String, pfad: String, daten: Option<Value>) -> Result<String, String> {
    let id = cockpit::schreiben(&state.data_dir, &op, &pfad, &daten.unwrap_or(Value::Null))?;
    let _ = app.emit("cockpit-geaendert", ());
    Ok(id)
}

/// Das Cockpit legt seine fertige Auswertung für Nova ab.
#[tauri::command]
pub fn cockpit_auswertung(state: State<'_, AppState>, daten: Value) -> Result<(), String> {
    cockpit::auswertung_speichern(&state.data_dir, &daten)
}

/// Diagramme + Auswertung für die Bühne im Hauptfenster.
#[tauri::command]
pub fn finanzen_ansicht(state: State<'_, AppState>) -> Result<Value, String> {
    cockpit::ansicht(&state.data_dir)
}

/// Holt die Zahlen aus dem alten Claude-Cockpit (Datei „Nova-Finanzen.json“). Der alte Stand wird gesichert.
#[tauri::command]
pub fn cockpit_uebernehmen(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let benutzer = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).map_err(|_| "Benutzerordner nicht gefunden.".to_string())?;
    let text = cockpit::uebernehmen(&state.data_dir, std::path::Path::new(&benutzer))?;
    let _ = app.emit("cockpit-geaendert", ());
    Ok(text)
}

#[tauri::command]
pub fn cockpit_bild(state: State<'_, AppState>, b64: String, typ: Option<String>) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|_| "Bild nicht lesbar.".to_string())?;
    cockpit::bild_speichern(&state.data_dir, &bytes, typ.as_deref().unwrap_or(""))
}

/// Fragen aus dem Cockpit (z. B. Lohnzettel lesen) – nur über freie KIs.
#[tauri::command]
pub async fn cockpit_ki(state: State<'_, AppState>, text: String, bilder: Option<Vec<String>>) -> Result<String, String> {
    let s = state.settings();
    nova_core::freellm::frage_mit_bildern(&s, &text, &bilder.unwrap_or_default()).await
}

#[tauri::command]
pub fn cockpit_oeffnen(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("finanzen") {
        let _ = w.unminimize();
        let _ = w.show();
        return w.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(&app, "finanzen", WebviewUrl::App("finanzen.html".into()))
        .title("Finanz-Cockpit")
        // Frei auf dem Hauptbildschirm: ohne Rahmen, durchsichtig, die Glaskarten liegen direkt auf dem Desktop
        .inner_size(1180.0, 820.0)
        .min_inner_size(420.0, 560.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .maximized(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Was in seinen Finanzen diesen Monat fehlt oder komisch aussieht (geprüft, nicht geschätzt). Leer = alles unauffällig.
#[tauri::command]
pub fn finanz_hinweise(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let stand = cockpit::lesen(&state.data_dir)?;
    let jetzt = chrono::Local::now();
    Ok(nova_core::tools::finanzen::auffaelligkeiten(&stand, &jetzt.format("%Y-%m").to_string(), &jetzt.format("%Y-%m-%d").to_string()))
}

/// Die frühere Brücke zum Claude-Cockpit braucht es nicht mehr.
#[tauri::command]
pub fn bruecke_einrichten() -> Result<String, String> {
    Ok("Die Brücke braucht es nicht mehr: Dein Finanz-Cockpit läuft jetzt direkt in Nova („Finanz-Cockpit öffnen“). \
        Alte Zahlen aus dem Claude-Cockpit holst du mit „Aus Claude-Cockpit übernehmen“."
        .into())
}

/// Brillen-Schlüssel für die Brillen-App (`brille/`, MentraOS) – die UI kopiert ihn als `NOVA_SCHLUESSEL=…`.
#[tauri::command]
pub fn brille_zugang(state: State<'_, AppState>) -> Result<String, String> {
    state.link.brille_schluessel().map_err(|e| format!("Brillen-Schlüssel nicht anlegbar: {e}"))
}

/// Link für die Brillen-Web-App (Meta Ray-Ban Display) mit eigenem Schlüssel hinter `#`.
/// `neu` = neuer Schlüssel, der alte Link geht sofort nicht mehr.
#[tauri::command]
pub fn brille_web_link(state: State<'_, AppState>, neu: Option<bool>) -> Result<String, String> {
    state.link.brille_web_link(neu.unwrap_or(false)).map_err(|e| format!("Brillen-Link nicht anlegbar: {e}"))
}

#[tauri::command]
pub async fn freellm_starten(state: State<'_, AppState>) -> Result<String, String> {
    let s = state.settings();
    let text = nova_core::freellm::starten(&s).await?;
    crate::schnell::protokoll("werkzeug", &text);
    Ok(text)
}
