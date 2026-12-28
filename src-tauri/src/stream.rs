//! Knöpfe und Sprachbefehle rund um den Stream. Die Arbeit machen die Werkzeuge im Kern.

use crate::{schnell, AppState};
use serde_json::json;
use tauri::State;

async fn werkzeug(state: &State<'_, AppState>, name: &str, args: serde_json::Value) -> Result<String, String> {
    let (text, fehler) = state.brain.registry().call(name, &args).await;
    if fehler {
        schnell::protokoll("fehler", &format!("{name}: {text}"));
        Err(text)
    } else {
        Ok(text)
    }
}

/// „Twitch verbinden“: öffnet die Anmeldung im Browser und gibt Adresse + Code zurück.
#[tauri::command]
pub async fn twitch_verbinden(state: State<'_, AppState>) -> Result<String, String> {
    let text = werkzeug(&state, "stream_konto_verbinden", json!({"plattform": "twitch"})).await?;
    schnell::protokoll("werkzeug", "Twitch-Anmeldung gestartet");
    // Nur Adresse und Code – der Rest der Antwort ist ein Hinweis an die KI
    Ok(text.lines().take(2).collect::<Vec<_>>().join("\n"))
}

#[tauri::command]
pub async fn twitch_pruefen(state: State<'_, AppState>) -> Result<String, String> {
    werkzeug(&state, "twitch_pruefen", json!({})).await
}

/// „Clip das“
#[tauri::command]
pub async fn clip(state: State<'_, AppState>) -> Result<String, String> {
    werkzeug(&state, "clip", json!({})).await
}
