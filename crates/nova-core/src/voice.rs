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

fn explain(status: u16, body: &str) -> String {
    let lower = body.to_lowercase();
    if lower.contains("quota") || lower.contains("credits") {
        return "ElevenLabs-Credits aufgebraucht.".into();
    }
    match status {
        401 => "ElevenLabs-Schlüssel ungültig.".into(),
        402 => "ElevenLabs verlangt ein Abo für diese Stimme. Nimm eine Standardstimme (premade) oder upgrade.".into(),
        429 => "ElevenLabs-Credits aufgebraucht oder zu viele Anfragen.".into(),
        _ => format!("ElevenLabs-Fehler {status}: {}", body.chars().take(200).collect::<String>()),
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
