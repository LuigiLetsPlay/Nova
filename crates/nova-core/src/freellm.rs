//! FreeLLMAPI: der lokale Sammel-Zugang zu den kostenlosen KIs. Hier nur das Nachfragen, wie es ihm geht.

use crate::settings::Settings;
use serde_json::Value;
use std::time::Duration;

/// Fragt FreeLLMAPI nach seinen Anbietern: (Liste, Fehlertext).
pub async fn anbieter(s: &Settings) -> (Vec<Value>, String) {
    if s.freellm_key.is_empty() || s.freellm_url.is_empty() {
        return (vec![], "nicht eingerichtet".into());
    }
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(4)).build() {
        Ok(c) => c,
        Err(e) => return (vec![], e.to_string()),
    };
    let r = client.get(format!("{}/providers", s.freellm_base())).bearer_auth(&s.freellm_key).send().await;
    match r {
        Err(_) => (vec![], "FreeLLMAPI läuft nicht (keine Verbindung)".into()),
        Ok(r) if r.status().as_u16() == 401 => (vec![], "der Unified Key stimmt nicht".into()),
        Ok(r) if !r.status().is_success() => (vec![], format!("Fehler {}", r.status().as_u16())),
        Ok(r) => match r.json::<Value>().await {
            Ok(v) => {
                let l = v["providers"].as_array().cloned().unwrap_or_default();
                let leer = l.is_empty();
                (l, if leer { "in FreeLLMAPI ist noch kein Schlüssel eingetragen".into() } else { String::new() })
            }
            Err(e) => (vec![], e.to_string()),
        },
    }
}

/// Wo FreeLLMAPI auf dem PC liegt (übliche Installationsorte).
pub fn exe_finden() -> Option<std::path::PathBuf> {
    let mut orte = Vec::new();
    for (var, unter) in [("LOCALAPPDATA", "Programs"), ("ProgramFiles", "")] {
        let Ok(basis) = std::env::var(var) else { continue };
        for ordner in ["FreeLLMAPI", "freellmapi", "freellmapi-desktop"] {
            orte.push(std::path::Path::new(&basis).join(unter).join(ordner).join("FreeLLMAPI.exe"));
        }
    }
    orte.into_iter().find(|p| p.is_file())
}

/// Startet FreeLLMAPI, wenn es nicht läuft.
pub async fn starten(s: &Settings) -> Result<String, String> {
    let (_, fehler) = anbieter(s).await;
    if !fehler.contains("läuft nicht") {
        return Ok("FreeLLMAPI läuft schon.".into());
    }
    let exe = exe_finden().ok_or("FreeLLMAPI ist auf diesem PC nicht installiert (oder liegt an einem unüblichen Ort). Starte es einmal von Hand.")?;
    std::process::Command::new(&exe).current_dir(exe.parent().unwrap_or(std::path::Path::new("."))).spawn().map_err(|e| format!("FreeLLMAPI ließ sich nicht starten: {e}"))?;
    Ok("FreeLLMAPI wird gestartet (dauert ein paar Sekunden).".into())
}

/// Eine Frage mit Bildern (JPEG, base64) an eine freie KI, die sehen kann: zuerst direkt Google (kostenloser
/// Schlüssel aus den Einstellungen), sonst über FreeLLMAPI. Ohne Bilder geht es einfach an FreeLLMAPI.
pub async fn frage_mit_bildern(s: &Settings, text: &str, bilder: &[String]) -> Result<String, String> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(60)).build().map_err(|e| e.to_string())?;
    if bilder.is_empty() {
        return crate::tools::ki::ask(&client, s, crate::tools::ki::model_for("stark"), "", text).await.map(|(a, _)| a).map_err(|e| e.0);
    }
    let mut letzter = String::new();
    if !s.frei_google_key.is_empty() {
        let mut parts = vec![serde_json::json!({"text": text})];
        parts.extend(bilder.iter().map(|b| serde_json::json!({"inline_data": {"mime_type": "image/jpeg", "data": b}})));
        let body = serde_json::json!({"contents": [{"parts": parts}]});
        for modell in ["gemini-flash-latest", "gemini-2.5-flash"] {
            let r = client
                .post(format!("https://generativelanguage.googleapis.com/v1beta/models/{modell}:generateContent"))
                .header("x-goog-api-key", &s.frei_google_key)
                .json(&body)
                .send()
                .await;
            match r {
                Ok(r) if r.status().is_success() => {
                    let v: Value = r.json().await.unwrap_or(Value::Null);
                    let a: String = v["candidates"][0]["content"]["parts"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect();
                    if !a.trim().is_empty() {
                        return Ok(a.trim().to_string());
                    }
                    letzter = "Google gab keine Antwort".into();
                }
                Ok(r) => letzter = format!("Google-Bild-KI: Fehler {}", r.status().as_u16()),
                Err(_) => letzter = "Google-Bild-KI nicht erreichbar".into(),
            }
        }
    }
    // Ersatz: FreeLLMAPI mit Bildern (OpenAI-Format)
    if !s.freellm_key.is_empty() {
        let mut inhalt = vec![serde_json::json!({"type": "text", "text": text})];
        inhalt.extend(bilder.iter().map(|b| serde_json::json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{b}")}})));
        let r = client
            .post(format!("{}/chat/completions", s.freellm_base()))
            .bearer_auth(&s.freellm_key)
            .json(&serde_json::json!({"model": "auto", "messages": [{"role": "user", "content": inhalt}]}))
            .send()
            .await;
        if let Ok(r) = r {
            if r.status().is_success() {
                let v: Value = r.json().await.unwrap_or(Value::Null);
                if let Some(a) = v["choices"][0]["message"]["content"].as_str().filter(|a| !a.trim().is_empty()) {
                    return Ok(a.trim().to_string());
                }
            }
        }
    }
    Err(if letzter.is_empty() {
        "Zum Lesen von Bildern fehlt ein Schlüssel: Einstellungen → Freie KIs → Google AI Studio.".into()
    } else {
        format!("Das Bild konnte gerade keine freie KI lesen ({letzter}).")
    })
}
