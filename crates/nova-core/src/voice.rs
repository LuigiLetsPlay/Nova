//! Stimme über ElevenLabs: Text -> Sprache (MP3) und Sprache -> Text (Scribe).

use crate::settings::Settings;
use reqwest::multipart;
use std::time::Duration;

const TTS_URL: &str = "https://api.elevenlabs.io/v1/text-to-speech";
const STT_URL: &str = "https://api.elevenlabs.io/v1/speech-to-text";

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .expect("HTTP-Client")
}

/// Die eigentliche Meldung von ElevenLabs (steht meist in detail.message).
fn detail(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let d = &v["detail"];
    d["message"].as_str().or(d.as_str()).unwrap_or(body).chars().take(300).collect()
}

fn explain(status: u16, body: &str) -> String {
    let lower = body.to_lowercase();
    if lower.contains("quota") || lower.contains("credits") {
        return format!("ElevenLabs-Credits aufgebraucht. ({})", detail(body));
    }
    if status == 401 || lower.contains("invalid_api_key") || lower.contains("api key") {
        let mut msg = format!("ElevenLabs-Schlüssel ungültig: {}", detail(body));
        if lower.contains("key id") {
            msg.push_str(" Du hast die Schlüssel-ID eingetragen. Der richtige Schlüssel beginnt mit sk_ und wird nur beim Erstellen einmal angezeigt.");
        } else if lower.contains("permission") || lower.contains("missing_permissions") {
            msg.push_str(" Gib dem Schlüssel bei ElevenLabs die Rechte für Text-to-Speech und Speech-to-Text.");
        }
        return msg;
    }
    match status {
        402 => "ElevenLabs verlangt ein Abo für diese Stimme. Nimm eine Standardstimme (premade) oder upgrade.".into(),
        429 => "ElevenLabs-Credits aufgebraucht oder zu viele Anfragen.".into(),
        _ => format!("ElevenLabs-Fehler {status}: {}", detail(body)),
    }
}

/// Gibt MP3-Bytes zurück.
pub async fn speak(settings: &Settings, text: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        !settings.elevenlabs_api_key.is_empty(),
        "Kein ElevenLabs-Schlüssel"
    );
    let resp = client()
        .post(format!("{TTS_URL}/{}", settings.elevenlabs_voice_id))
        .query(&[("output_format", "mp3_44100_128")])
        .header("xi-api-key", &settings.elevenlabs_api_key)
        .json(&serde_json::json!({"text": text, "model_id": settings.elevenlabs_model}))
        .send()
        .await?;
    let status = resp.status().as_u16();
    if status != 200 {
        anyhow::bail!(explain(status, &resp.text().await.unwrap_or_default()));
    }
    Ok(resp.bytes().await?.to_vec())
}

/// ElevenLabs gerade überspringen? (Schlüssel ungültig oder Credits leer: bis wann, Unix-Sekunden)
static ELEVEN_PAUSE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Lohnt sich ElevenLabs gerade? (Schlüssel da und nicht pausiert)
pub fn eleven_usable(settings: &Settings) -> bool {
    !settings.elevenlabs_api_key.is_empty() && now() >= ELEVEN_PAUSE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Nach einem ElevenLabs-Fehler: bei ungültigem Schlüssel oder leeren Credits eine Weile nicht mehr fragen.
static LAST_PROBLEM: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Letzter ElevenLabs-Fehler (einmal abholen, damit die Oberfläche ihn zeigt, auch wenn der Ersatz geklappt hat).
pub fn take_problem() -> String {
    std::mem::take(&mut *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()))
}

fn maybe_pause(err: &str) {
    *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = err.to_string();
    let secs = if err.contains("ungültig") || err.contains("aufgebraucht") { 30 * 60 } else { 0 };
    if secs > 0 {
        ELEVEN_PAUSE.store(now() + secs, std::sync::atomic::Ordering::Relaxed);
        crate::freistimme::ensure_installed();
    }
}

/// Neuer Schlüssel gespeichert: ElevenLabs gleich wieder versuchen.
pub fn reset_pause() {
    ELEVEN_PAUSE.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// Sprache -> Text, mit Ersatz: erst ElevenLabs, dann freie KIs (FreeLLMAPI, Whisper), dann Whisper auf dem PC.
/// `pcm` = dieselbe Aufnahme als 16-kHz-Mono (für Whisper auf dem PC).
pub async fn transcribe_any(settings: &Settings, audio: Vec<u8>, mime: &str, pcm: Option<Vec<i16>>) -> anyhow::Result<String> {
    let mut why = String::new();
    if eleven_usable(settings) {
        match transcribe(settings, audio.clone(), mime).await {
            Ok(t) => return Ok(t),
            Err(e) => {
                why = e.to_string();
                maybe_pause(&why);
            }
        }
    } else if settings.elevenlabs_api_key.is_empty() {
        crate::freistimme::ensure_installed();
    }
    if settings.freellm_on() {
        if let Ok(t) = transcribe_freellm(settings, audio.clone(), mime).await {
            return Ok(t);
        }
    }
    match pcm {
        Some(p) if !p.is_empty() => crate::freistimme::transcribe(&p, &settings.language).await.map_err(|e| {
            if why.is_empty() { e } else { anyhow::anyhow!("{why} {e}") }
        }),
        _ => anyhow::bail!(if why.is_empty() { "Keine Spracherkennung verfügbar.".to_string() } else { why }),
    }
}

/// Spracherkennung über FreeLLMAPI (OpenAI-Format, falls der Router Whisper anbietet, z. B. über Groq).
async fn transcribe_freellm(settings: &Settings, audio: Vec<u8>, mime: &str) -> anyhow::Result<String> {
    let ext = if mime.contains("ogg") { "ogg" } else if mime.contains("wav") { "wav" } else { "webm" };
    let part = multipart::Part::bytes(audio).file_name(format!("aufnahme.{ext}")).mime_str(mime)?;
    let form = multipart::Form::new()
        .text("model", "whisper-large-v3")
        .text("language", settings.language.clone())
        .part("file", part);
    let resp = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?
        .post(format!("{}/audio/transcriptions", settings.freellm_base()))
        .bearer_auth(&settings.freellm_key)
        .multipart(form)
        .send()
        .await?;
    anyhow::ensure!(resp.status().is_success(), "FreeLLMAPI-Spracherkennung {}", resp.status());
    let v: serde_json::Value = resp.json().await?;
    let text = v["text"].as_str().ok_or_else(|| anyhow::anyhow!("keine Antwort"))?;
    Ok(text.trim().to_string())
}

/// Text -> Sprache mit Ersatz. Gibt (Audio-Bytes, MIME-Typ) zurück: ElevenLabs (MP3), sonst Piper auf dem PC (WAV).
pub async fn speak_any(settings: &Settings, text: &str, free_only: bool) -> anyhow::Result<(Vec<u8>, &'static str)> {
    let mut why = String::new();
    if !free_only && eleven_usable(settings) {
        match speak(settings, text).await {
            Ok(mp3) => return Ok((mp3, "audio/mpeg")),
            Err(e) => {
                why = e.to_string();
                maybe_pause(&why);
            }
        }
    }
    crate::freistimme::speak(text).await.map(|w| (w, "audio/wav")).map_err(|e| {
        if why.is_empty() { e } else { anyhow::anyhow!("{why} {e}") }
    })
}

/// Wandelt eine Aufnahme (z.B. audio/webm vom Mikrofon) in Text um.
pub async fn transcribe(settings: &Settings, audio: Vec<u8>, mime: &str) -> anyhow::Result<String> {
    anyhow::ensure!(
        !settings.elevenlabs_api_key.is_empty(),
        "Kein ElevenLabs-Schlüssel für die Spracherkennung"
    );
    let ext = if mime.contains("ogg") {
        "ogg"
    } else if mime.contains("wav") {
        "wav"
    } else {
        "webm"
    };
    let part = multipart::Part::bytes(audio)
        .file_name(format!("aufnahme.{ext}"))
        .mime_str(mime)?;
    let form = multipart::Form::new()
        .text("model_id", settings.stt_model.clone())
        .text("language_code", settings.language.clone())
        .part("file", part);
    let resp = client()
        .post(STT_URL)
        .header("xi-api-key", &settings.elevenlabs_api_key)
        .multipart(form)
        .send()
        .await?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        anyhow::bail!(explain(status, &body));
    }
    let v: serde_json::Value = serde_json::from_str(&body)?;
    Ok(v["text"].as_str().unwrap_or("").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_key_problems() {
        let b = r#"{"detail":{"type":"authentication_error","code":"invalid_api_key","message":"API key ID used as API key"}}"#;
        let e = explain(400, b);
        assert!(e.contains("ungültig") && e.contains("API key ID") && e.contains("sk_"), "{e}");
        let e = explain(401, r#"{"detail":{"status":"missing_permissions","message":"The API key is missing the permission speech_to_text"}}"#);
        assert!(e.contains("speech_to_text") && e.contains("Rechte"), "{e}");
        assert!(explain(401, r#"{"detail":{"message":"quota exceeded"}}"#).contains("aufgebraucht"));
    }

    #[test]
    fn pause_after_bad_key() {
        let s = Settings { elevenlabs_api_key: "x".into(), ..Default::default() };
        reset_pause();
        assert!(eleven_usable(&s));
        maybe_pause("ElevenLabs-Schlüssel ungültig.");
        assert!(!eleven_usable(&s));
        reset_pause();
        maybe_pause("ElevenLabs-Fehler 500: kaputt");
        assert!(eleven_usable(&s));
        assert!(!eleven_usable(&Settings::default()));
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Voice {
    pub voice_id: String,
    pub name: String,
    pub category: String,
    pub description: String,
}

/// Stimmen, die der Schlüssel nutzen darf. "premade" geht auch im Gratis-Tarif.
pub async fn list_voices(settings: &Settings) -> anyhow::Result<Vec<Voice>> {
    anyhow::ensure!(
        !settings.elevenlabs_api_key.is_empty(),
        "Kein ElevenLabs-Schlüssel"
    );
    let resp = client()
        .get("https://api.elevenlabs.io/v1/voices")
        .header("xi-api-key", &settings.elevenlabs_api_key)
        .send()
        .await?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        anyhow::bail!(explain(status, &body));
    }
    let v: serde_json::Value = serde_json::from_str(&body)?;
    let mut voices: Vec<Voice> = v["voices"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|x| {
            let labels = &x["labels"];
            let description = ["gender", "accent", "description"]
                .iter()
                .filter_map(|k| labels[*k].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Voice {
                voice_id: x["voice_id"].as_str().unwrap_or("").into(),
                name: x["name"].as_str().unwrap_or("").into(),
                category: x["category"].as_str().unwrap_or("").into(),
                description,
            }
        })
        .collect();
    voices.sort_by(|a, b| {
        (a.category != "premade", &a.name).cmp(&(b.category != "premade", &b.name))
    });
    Ok(voices)
}
