//! Zustand für die Oberfläche: was eingerichtet ist, was läuft, wie viel verbraucht wurde – und der Selbsttest.
//!
//! Grundsatz: nur zeigen, was das Programm wirklich weiß. Lässt sich etwas nicht abfragen, steht dort der Grund
//! statt einer geratenen Zahl.

use crate::{AppState, CmdResult};
use nova_core::settings::Settings;
use nova_core::tools::skills;
use nova_core::{nutzung, voice};
use serde_json::{json, Value};
use tauri::State;

/// Ein Wert aus den Einstellungen, den dieser Kern nicht als eigenes Feld führt (z. B. google_maps_key).
fn extra(s: &Settings, name: &str) -> String {
    s.extra.get(name).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// Für das Gehirn-Bild und „Gehirn-Stand“: gelernte Fähigkeiten und welche KIs verbunden sind.
#[tauri::command]
pub async fn brain_overview(state: State<'_, AppState>) -> CmdResult<Value> {
    let s = state.settings();
    let (anbieter, frei_fehler) = nova_core::freellm::anbieter(&s).await;
    let faehigkeiten: Vec<Value> = skills::list(&state.data_dir.join("faehigkeiten"))
        .into_iter()
        .filter(|f| f.status != "wartet")
        .map(|f| json!({"name": f.meta.name, "beschreibung": f.meta.beschreibung}))
        .collect();
    Ok(json!({
        "skills": faehigkeiten,
        "claude": nova_core::abo::ClaudeCli::status().await.to_string() == "bereit",
        "chatgpt": s.chatgpt_abo && nova_core::abo::CodexCli::status().await.to_string() == "bereit",
        "freellm": !s.freellm_key.is_empty() && !s.freellm_url.is_empty(),
        "google": !s.frei_google_key.is_empty(),
        "groq": !s.frei_groq_key.is_empty(),
        "openrouter": !s.frei_openrouter_key.is_empty(),
        "anbieter": anbieter,
        "frei_fehler": frei_fehler,
    }))
}

/// Verbrauch: was Nova selbst mitgezählt hat. Den Verbrauch der einzelnen freien Anbieter kennt nur FreeLLMAPI.
#[tauri::command]
pub fn ki_nutzung() -> Value {
    json!({
        "eigene": nutzung::alle(),
        "frei": Value::Null,
        "frei_fehler": "steht im FreeLLMAPI-Dashboard",
    })
}

#[tauri::command]
pub fn stimmen_stand(state: State<'_, AppState>) -> Value {
    voice::stand(&state.settings())
}

/// Zugang fürs Echtzeit-Gespräch (Gemini Live direkt aus der Oberfläche): sein Google-AI-Studio-Schlüssel.
#[tauri::command]
pub fn echtzeit_zugang(state: State<'_, AppState>) -> Value {
    let s = state.settings();
    json!({"key": s.frei_google_key.trim(), "name": s.user_name, "stimme": s.google_stimme})
}

/// Was im Echtzeit-Gespräch gesagt wurde, ins Gedächtnis schreiben (damit Nova sich später erinnert).
#[tauri::command]
pub fn echtzeit_merken(state: State<'_, AppState>, du: String, nova: String) {
    let name = state.settings().user_name;
    if !du.trim().is_empty() {
        let _ = state.memory.log(&format!("{name} (Echtzeit)"), du.trim());
    }
    if !nova.trim().is_empty() {
        let _ = state.memory.log("Nova (Echtzeit)", nova.trim());
    }
}

/// Google-Maps-Schlüssel für die Karten in der Oberfläche (leer = kostenlose Einbettung).
#[tauri::command]
pub fn karten_zugang(state: State<'_, AppState>) -> String {
    extra(&state.settings(), "google_maps_key")
}

/// Daumen hoch/runter zu einem Bereich. Nova sieht die letzten Rückmeldungen im Kontext.
#[tauri::command]
pub fn feedback(state: State<'_, AppState>, bereich: String, gut: bool, text: Option<String>) -> CmdResult<()> {
    const KEY: &str = "_feedback";
    let mut list: Vec<Value> = state.memory.get_profile(KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    list.push(json!({
        "zeit": chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        "bereich": bereich.chars().take(60).collect::<String>(),
        "gut": gut,
        "text": text.unwrap_or_default().chars().take(400).collect::<String>(),
    }));
    let ab = list.len().saturating_sub(100);
    state
        .memory
        .set_profile(KEY, &serde_json::to_string(&list[ab..]).unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn person_vergessen(state: State<'_, AppState>, name: String) -> bool {
    state.voices.forget(&name)
}

/// „Funktioniert alles?“: prüft wirklich nach, statt nur Einstellungen vorzulesen.
#[tauri::command]
pub async fn selbsttest(state: State<'_, AppState>, abo_testen: Option<bool>) -> CmdResult<Value> {
    let s = state.settings();
    let (fakten, gespraeche, saetze) = state.memory.counts();
    let (anbieter, frei_fehler) = nova_core::freellm::anbieter(&s).await;
    let laufen: Vec<&str> = anbieter
        .iter()
        .filter(|a| matches!(a["status"].as_str(), Some("healthy") | Some("unknown")))
        .filter_map(|a| a["name"].as_str())
        .collect();
    let frei = if !laufen.is_empty() {
        json!({"ok": true, "text": laufen.join(", ")})
    } else if anbieter.is_empty() {
        json!({"ok": false, "text": frei_fehler})
    } else {
        json!({"ok": false, "text": "alle Anbieter sind gerade am Limit oder ihr Schlüssel ist kaputt"})
    };
    let claude = nova_core::abo::ClaudeCli::status().await.to_string();
    let chatgpt = nova_core::abo::CodexCli::status().await.to_string();
    let claude_test = if claude == "bereit" && abo_testen.unwrap_or(false) {
        match state.brain.abo_testen("Claude").await {
            Some(Ok(_)) => json!({"ok": true, "text": ""}),
            Some(Err(e)) => json!({"ok": false, "text": e}),
            None => json!({"ok": false, "text": "nicht angeschlossen"}),
        }
    } else if claude == "bereit" {
        json!({"ok": true, "text": ""})
    } else {
        Value::Null
    };
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "gedaechtnis": {"fakten": fakten, "gespraeche": gespraeche, "saetze": saetze},
        "frei": frei,
        "claude": claude,
        "claude_test": claude_test,
        "chatgpt": chatgpt,
        "chatgpt_an": s.chatgpt_abo,
        "stimme": {
            "cartesia": voice::cartesia_usable(&s),
            "fish": !extra(&s, "fish_api_key").is_empty(),
            "eleven": voice::eleven_usable(&s),
            "azure": voice::azure_on(&s),
        },
        "stimmschloss": s.voice_lock,
        "stimme_eingelernt": state.voices.profile().is_some(),
        // Ob eine gespeicherte Person wie er selbst klingt, kann dieser Kern noch nicht messen: nichts behaupten.
        "personen": state.voices.people().into_iter().map(|p| json!({"name": p.name, "wie_du": false})).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_liest_nur_texte() {
        let s: Settings = serde_json::from_str(r#"{"google_maps_key":" abc ","barge_in":true}"#).unwrap();
        assert_eq!(extra(&s, "google_maps_key"), "abc");
        assert_eq!(extra(&s, "barge_in"), "");
        assert_eq!(extra(&s, "fehlt"), "");
    }
}

/// Eine Zeile fürs Protokoll beim Start: woran es liegt, wenn Nova nicht hört (ohne irgendeinen Schlüssel zu zeigen).
pub fn start_zeile(s: &nova_core::settings::Settings, version: &str) -> String {
    let zuhoeren = if s.listen_mode == "immer" { "immer, auf das Weckwort" } else { "nur per Taste/Mikro-Knopf" };
    let live = if s.frei_google_key.trim().is_empty() { "fehlt (Live-Reden aus)" } else { "da" };
    let stimme = if s.voice_lock { "an" } else { "aus" };
    format!(
        "Nova {version} gestartet · Zuhören: {zuhoeren} · Google-Schlüssel fürs Live-Reden: {live} · Nur auf meine Stimme hören: {stimme}"
    )
}

#[cfg(test)]
mod start_tests {
    use super::*;

    #[test]
    fn start_zeile_zeigt_zustand_aber_keinen_schluessel() {
        let mut s = nova_core::settings::Settings::default();
        s.listen_mode = "immer".into();
        s.frei_google_key = "AIzaGEHEIM1234567890".into();
        let z = start_zeile(&s, "0.60.1");
        assert!(z.contains("0.60.1") && z.contains("immer") && z.contains("Live-Reden: da"), "{z}");
        assert!(!z.contains("AIza"));
        s.frei_google_key.clear();
        assert!(start_zeile(&s, "x").contains("fehlt"));
    }
}
