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

/// Schnellstes ElevenLabs-Modell: Flash v2.5 antwortet in einem Bruchteil der Zeit und kostet nur halb so viele
/// Credits. Das alte Standardmodell wird deshalb automatisch ersetzt.
fn tts_model(m: &str) -> &str {
    match m {
        "" | "eleven_multilingual_v2" => "eleven_flash_v2_5",
        other => other,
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
        .json(&serde_json::json!({"text": text, "model_id": tts_model(&settings.elevenlabs_model)}))
        .send()
        .await?;
    let status = resp.status().as_u16();
    if status != 200 {
        anyhow::bail!(explain(status, &resp.text().await.unwrap_or_default()));
    }
    Ok(resp.bytes().await?.to_vec())
}

/// Cartesia (Sonic): sehr schnelle Stimme mit Deutsch. Gibt MP3-Bytes zurück.
pub async fn speak_cartesia(settings: &Settings, text: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(!settings.cartesia_api_key.is_empty(), "Kein Cartesia-Schlüssel");
    let model = if settings.cartesia_model.is_empty() { "sonic-2" } else { &settings.cartesia_model };
    let resp = client()
        .post("https://api.cartesia.ai/tts/bytes")
        .header("X-API-Key", &settings.cartesia_api_key)
        .header("Cartesia-Version", "2024-11-13")
        .json(&serde_json::json!({
            "model_id": model,
            "transcript": text,
            "voice": {"mode": "id", "id": settings.cartesia_voice_id},
            "language": "de",
            "output_format": {"container": "mp3", "sample_rate": 44100, "bit_rate": 128000}
        }))
        .send()
        .await?;
    let status = resp.status().as_u16();
    if status != 200 {
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!(cartesia_error(status, &body));
    }
    Ok(resp.bytes().await?.to_vec())
}

/// Fish Audio: sehr natürliche Stimme. Schlüssel, Stimme und Modell stehen in den Einstellungen.
pub async fn speak_fish(settings: &Settings, text: &str) -> anyhow::Result<Vec<u8>> {
    let key = settings.extra_text("fish_api_key");
    anyhow::ensure!(!key.is_empty(), "Kein Fish-Audio-Schlüssel");
    let modell = settings.extra_text("fish_model");
    let mut body = serde_json::json!({"text": text, "format": "mp3", "mp3_bitrate": 128, "latency": "normal", "normalize": true});
    let stimme = settings.extra_text("fish_voice_id");
    if !stimme.is_empty() {
        body["reference_id"] = serde_json::json!(stimme);
    }
    let resp = client()
        .post("https://api.fish.audio/v1/tts")
        .bearer_auth(&key)
        .header("model", if modell.is_empty() { "s1" } else { modell.as_str() })
        .json(&body)
        .send()
        .await?;
    let status = resp.status().as_u16();
    if status != 200 {
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!(fish_error(status, &body));
    }
    Ok(resp.bytes().await?.to_vec())
}

fn fish_error(status: u16, body: &str) -> String {
    let lower = body.to_lowercase();
    if status == 401 || status == 403 {
        "Fish-Audio-Schlüssel ungültig (fish.audio → API Keys).".into()
    } else if status == 402 || lower.contains("credit") || lower.contains("balance") || lower.contains("quota") {
        "Fish-Audio-Credits aufgebraucht – Nova nimmt solange eine andere Stimme.".into()
    } else {
        format!("Fish-Audio-Fehler {status}: {}", detail(body))
    }
}

static FISH_PAUSE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub fn fish_usable(settings: &Settings) -> bool {
    !settings.extra_text("fish_api_key").is_empty() && now() >= FISH_PAUSE.load(std::sync::atomic::Ordering::Relaxed)
}

fn cartesia_error(status: u16, body: &str) -> String {
    let lower = body.to_lowercase();
    if status == 401 || lower.contains("api key") || lower.contains("unauthorized") {
        return "Cartesia-Schlüssel ungültig. Der Schlüssel steht im Cartesia-Dashboard unter API Keys.".into();
    }
    if lower.contains("credit") || lower.contains("quota") || status == 402 || status == 429 {
        return "Cartesia-Credits aufgebraucht – bis zum Nachladen springt Nova auf eine andere Stimme.".into();
    }
    format!("Cartesia-Fehler {status}: {}", body.chars().take(300).collect::<String>())
}

/// Lohnt sich Cartesia gerade? (Schlüssel da und nicht pausiert)
pub fn cartesia_usable(settings: &Settings) -> bool {
    !settings.cartesia_api_key.is_empty() && now() >= CARTESIA_PAUSE.load(std::sync::atomic::Ordering::Relaxed)
}
static CARTESIA_PAUSE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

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
    // Zuerst Whisper (groß) über Groq: kostenlos, schnell, versteht Dialekt (Südtirolerisch) und mehrere Sprachen
    if !settings.frei_groq_key.is_empty() {
        match transcribe_groq(settings, audio.clone(), mime).await {
            Ok(t) if !t.is_empty() => return Ok(t),
            Ok(_) => {}
            Err(e) => log::warn!("Groq-Spracherkennung: {e}"),
        }
    }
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
    if azure_on(settings) {
        if let Some(p) = pcm.as_ref().filter(|p| !p.is_empty()) {
            match transcribe_azure(settings, p).await {
                Ok(t) => return Ok(t),
                Err(e) => log::warn!("Azure-Spracherkennung: {e}"),
            }
        }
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

/// Hinweis an Whisper: wie er spricht (hilft bei Dialekt und Namen)
pub const STT_HINT: &str = "Gespräch mit Nova, dem Assistenten von Varo. Er spricht Südtiroler Dialekt (Deutsch), \
manchmal Italienisch oder Englisch. Schreib es in normalem Deutsch bzw. der gesprochenen Sprache.";

/// Spracherkennung mit Whisper large-v3 über Groq (kostenlose Stufe, Sprache wird selbst erkannt).
async fn transcribe_groq(settings: &Settings, audio: Vec<u8>, mime: &str) -> anyhow::Result<String> {
    let ext = if mime.contains("ogg") { "ogg" } else if mime.contains("wav") { "wav" } else { "webm" };
    let part = multipart::Part::bytes(audio).file_name(format!("aufnahme.{ext}")).mime_str(mime)?;
    let form = multipart::Form::new()
        .text("model", "whisper-large-v3")
        .text("prompt", STT_HINT)
        .text("temperature", "0")
        .part("file", part);
    let resp = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()?
        .post("https://api.groq.com/openai/v1/audio/transcriptions")
        .bearer_auth(&settings.frei_groq_key)
        .multipart(form)
        .send()
        .await?;
    anyhow::ensure!(resp.status().is_success(), "Groq {}", resp.status());
    let v: serde_json::Value = resp.json().await?;
    let t = v["text"].as_str().unwrap_or("").trim().to_string();
    Ok(if whisper_ghost(&t) { String::new() } else { t })
}

/// Whisper erfindet bei Stille gern Sätze aus Fernseh-Untertiteln: die zählen nicht.
pub fn whisper_ghost(t: &str) -> bool {
    let l = t.to_lowercase();
    l.is_empty()
        || ["untertitel", "vielen dank fürs zuschauen", "danke fürs zuschauen", "copyright", "amara.org", "swr 20", "zdf", "bis zum nächsten mal"]
            .iter()
            .any(|g| l.contains(g))
        || l.contains("südtiroler dialekt")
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

fn xml_escape(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

pub fn azure_on(s: &Settings) -> bool {
    !s.azure_speech_key.is_empty() && !s.azure_speech_region.is_empty()
}

fn azure_error(status: u16, body: &str) -> String {
    match status {
        401 | 403 => "Azure-Speech-Schlüssel oder Region falsch.".into(),
        429 => "Azure-Speech: Gratis-Kontingent für diesen Monat aufgebraucht.".into(),
        _ => format!("Azure-Speech-Fehler {status}: {}", body.chars().take(200).collect::<String>()),
    }
}

/// Text -> MP3 über Microsoft Azure Speech (neuronale Stimmen, Gratis-Stufe).
pub async fn speak_azure(s: &Settings, text: &str) -> anyhow::Result<Vec<u8>> {
    let lang = s.azure_voice.split('-').take(2).collect::<Vec<_>>().join("-");
    let ssml = format!(
        "<speak version='1.0' xml:lang='{lang}'><voice name='{}'>{}</voice></speak>",
        xml_escape(&s.azure_voice),
        xml_escape(text)
    );
    let resp = client()
        .post(format!("https://{}.tts.speech.microsoft.com/cognitiveservices/v1", s.azure_speech_region))
        .header("Ocp-Apim-Subscription-Key", &s.azure_speech_key)
        .header("Content-Type", "application/ssml+xml")
        .header("X-Microsoft-OutputFormat", "audio-24khz-48kbitrate-mono-mp3")
        .header("User-Agent", "Nova")
        .body(ssml)
        .send()
        .await?;
    let status = resp.status().as_u16();
    if status != 200 {
        anyhow::bail!(azure_error(status, &resp.text().await.unwrap_or_default()));
    }
    Ok(resp.bytes().await?.to_vec())
}

/// 16-kHz-Aufnahme -> Text über Azure Speech (kurze Sätze).
pub async fn transcribe_azure(s: &Settings, pcm: &[i16]) -> anyhow::Result<String> {
    let samples: Vec<f32> = pcm.iter().map(|x| *x as f32 / 32768.0).collect();
    let lang = match s.language.as_str() {
        "" | "de" => "de-DE".to_string(),
        l if l.contains('-') => l.to_string(),
        l => format!("{l}-{}", l.to_uppercase()),
    };
    let resp = client()
        .post(format!(
            "https://{}.stt.speech.microsoft.com/speech/recognition/conversation/cognitiveservices/v1",
            s.azure_speech_region
        ))
        .query(&[("language", lang.as_str())])
        .header("Ocp-Apim-Subscription-Key", &s.azure_speech_key)
        .header("Content-Type", "audio/wav; codecs=audio/pcm; samplerate=16000")
        .body(crate::hearing::wav(&samples))
        .send()
        .await?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        anyhow::bail!(azure_error(status, &body));
    }
    let v: serde_json::Value = serde_json::from_str(&body)?;
    Ok(v["DisplayText"].as_str().unwrap_or("").trim().to_string())
}

/// ElevenLabs-Schlüssel prüfen: gültig? wie viele Zeichen sind noch übrig?
pub async fn check_eleven_key(key: &str) -> String {
    let key = key.trim();
    if key.is_empty() {
        return "Kein ElevenLabs-Schlüssel eingetragen.".into();
    }
    if !key.starts_with("sk_") {
        return "Das ist kein ElevenLabs-API-Schlüssel: Der richtige beginnt mit sk_ (nicht die Schlüssel-ID). Leg bei \
                ElevenLabs unter „API Keys“ einen neuen an und kopier ihn direkt beim Erstellen."
            .into();
    }
    let resp = match client()
        .get("https://api.elevenlabs.io/v1/user/subscription")
        .header("xi-api-key", key)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return format!("ElevenLabs nicht erreichbar: {e}"),
    };
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        // Schlüssel ohne Leserecht fürs Konto ist trotzdem gültig für Stimme/Erkennung
        if body.contains("missing_permissions") && body.contains("user_read") {
            return "Schlüssel ist gültig (Credits kann ich ohne Recht „User lesen“ nicht anzeigen).".into();
        }
        return explain(status, &body);
    }
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    let (used, limit) = (v["character_count"].as_i64().unwrap_or(0), v["character_limit"].as_i64().unwrap_or(0));
    let left = (limit - used).max(0);
    if left == 0 && limit > 0 {
        "Schlüssel ist gültig, aber die Credits sind für diesen Monat aufgebraucht.".into()
    } else {
        format!("Schlüssel ist gültig. Noch {left} von {limit} Zeichen übrig diesen Monat.")
    }
}

/// Google-Gemini-Stimmen (kostenlos mit dem AI-Studio-Schlüssel). Neueste zuerst; welches Modell klappt, merkt sich Nova.
/// Jedes Modell hat sein eigenes Gratis-Kontingent: ist eins voll, kommt das nächste dran.
const GEMINI_TTS: [&str; 6] = [
    "gemini-3.8-flash-tts",
    "gemini-3.8-flash-lite-tts",
    "gemini-3.1-flash-tts-preview",
    "gemini-2.5-flash-tts",
    "gemini-2.5-flash-preview-tts",
    "gemini-2.5-pro-preview-tts",
];
/// Pro Modell: bis wann (Unix-Sekunden) es im Limit ist
static GEMINI_MODEL_PAUSE: std::sync::Mutex<Vec<(&'static str, i64)>> = std::sync::Mutex::new(Vec::new());

/// Wie lange ein Google-Limit dauert: Minutenlimit laut retryDelay (sonst 60 s), Tageslimit bis zum Reset (09:00 UTC).
pub fn gemini_retry_secs(body: &str, now: chrono::DateTime<chrono::Utc>) -> i64 {
    if body.contains("PerDay") {
        let reset = now.date_naive().and_hms_opt(9, 0, 0).unwrap().and_utc();
        let reset = if reset <= now { reset + chrono::Duration::days(1) } else { reset };
        return (reset - now).num_seconds();
    }
    body.split("\"retryDelay\"")
        .nth(1)
        .and_then(|r| r.split('"').nth(1))
        .and_then(|d| d.trim_end_matches('s').parse::<f64>().ok())
        .map(|d| d.ceil() as i64 + 2)
        .unwrap_or(60)
}
static GEMINI_OK: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);
/// Im Limit: bis dann (Unix-Sekunden) die Google-Stimme auslassen
static GEMINI_PAUSE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub fn gemini_on(s: &Settings) -> bool {
    !s.frei_google_key.is_empty() && s.google_stimme != "aus"
        && chrono::Utc::now().timestamp() >= GEMINI_PAUSE.load(std::sync::atomic::Ordering::SeqCst)
}

/// Rohes 16-Bit-PCM (mono) in eine WAV-Datei packen.
pub fn wav_from_pcm(pcm: &[u8], rate: u32) -> Vec<u8> {
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

/// Antwort von Gemini (inlineData) -> WAV
pub fn gemini_audio(v: &serde_json::Value) -> Option<Vec<u8>> {
    use base64::Engine;
    let parts = v["candidates"][0]["content"]["parts"].as_array()?;
    let d = parts.iter().find_map(|p| p.get("inlineData").or_else(|| p.get("inline_data")))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(d["data"].as_str()?.trim()).ok()?;
    let mime = d["mimeType"].as_str().or_else(|| d["mime_type"].as_str()).unwrap_or("").to_lowercase();
    if bytes.starts_with(b"RIFF") || mime.contains("wav") {
        return Some(bytes);
    }
    let rate = mime.split(';').find_map(|p| p.trim().strip_prefix("rate=")).and_then(|r| r.parse().ok()).unwrap_or(24_000);
    Some(wav_from_pcm(&bytes, rate))
}

/// Text -> WAV über eine Google-Gemini-Stimme.
pub async fn speak_gemini(s: &Settings, text: &str) -> anyhow::Result<Vec<u8>> {
    let known = *GEMINI_OK.lock().unwrap_or_else(|e| e.into_inner());
    let models: Vec<&'static str> = known.into_iter().chain(GEMINI_TTS.iter().copied().filter(|m| Some(*m) != known)).collect();
    let body = serde_json::json!({
        "contents": [{"parts": [{"text": text}]}],
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {"voiceConfig": {"prebuiltVoiceConfig": {"voiceName": s.google_stimme}}}
        }
    });
    let mut last = anyhow::anyhow!("Keine Google-Stimme erreichbar");
    let now = chrono::Utc::now().timestamp();
    let paused: Vec<(&str, i64)> = GEMINI_MODEL_PAUSE.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|(_, t)| *t > now).collect();
    let mut limited: Option<i64> = None;
    for m in models {
        if let Some((_, t)) = paused.iter().find(|(pm, _)| *pm == m) {
            limited = Some(limited.map_or(*t, |l: i64| l.min(*t)));
            continue;
        }
        let resp = client()
            .post(format!("https://generativelanguage.googleapis.com/v1beta/models/{m}:generateContent"))
            .header("x-goog-api-key", &s.frei_google_key)
            .json(&body)
            .send()
            .await?;
        let status = resp.status().as_u16();
        let txt = resp.text().await.unwrap_or_default();
        match status {
            200 => {
                let v: serde_json::Value = serde_json::from_str(&txt)?;
                if let Some(wav) = gemini_audio(&v) {
                    *GEMINI_OK.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
                    return Ok(wav);
                }
                last = anyhow::anyhow!("Google-Stimme: kein Ton in der Antwort");
            }
            429 => {
                // Dieses Modell ist im Gratis-Limit: merken, wie lange, und das nächste Modell probieren
                let until = now + gemini_retry_secs(&txt, chrono::Utc::now());
                let mut p = GEMINI_MODEL_PAUSE.lock().unwrap_or_else(|e| e.into_inner());
                p.retain(|(pm, t)| *pm != m && *t > now);
                p.push((m, until));
                limited = Some(limited.map_or(until, |l| l.min(until)));
            }
            401 | 403 => anyhow::bail!("Google-Schlüssel abgelehnt (Google AI Studio)."),
            _ => last = anyhow::anyhow!("Google-Stimme {m}: Fehler {status}: {}", txt.chars().take(150).collect::<String>()),
        }
    }
    if let Some(until) = limited {
        // Alle erreichbaren Modelle im Limit: so lange nicht mehr fragen
        GEMINI_PAUSE.store(until, std::sync::atomic::Ordering::SeqCst);
        let mins = (until - now + 59) / 60;
        let wann = if mins > 120 { "bis morgen früh".to_string() } else if mins <= 1 { "für eine Minute".to_string() } else { format!("für etwa {mins} Minuten") };
        anyhow::bail!("Google-Stimme: Gratis-Limit erreicht, {wann} spreche ich mit einer anderen Stimme.");
    }
    Err(last)
}

/// Text -> Sprache mit Ersatz. Gibt (Audio-Bytes, MIME-Typ) zurück: ElevenLabs (MP3), sonst Piper auf dem PC (WAV).
pub async fn speak_any(settings: &Settings, text: &str, free_only: bool) -> anyhow::Result<(Vec<u8>, &'static str)> {
    speak_any_opts(settings, text, free_only, true).await
}

/// Wie speak_any; `gemini = false` spart das knappe Google-Kontingent (z. B. für vorab vertonte Füllsätze).
pub async fn speak_any_opts(settings: &Settings, text: &str, free_only: bool, gemini: bool) -> anyhow::Result<(Vec<u8>, &'static str)> {
    let mut why = String::new();
    // Cartesia zuerst, wenn eingerichtet (sehr schnell, Deutsch) – außer im Nur-kostenlos-Modus.
    if !free_only && settings.voice_engine != "kostenlos" && cartesia_usable(settings) {
        match speak_cartesia(settings, text).await {
            Ok(mp3) => return Ok((merke("Cartesia", mp3), "audio/mpeg")),
            Err(e) => {
                why = e.to_string();
                let low = why.to_lowercase();
                if low.contains("credit") || low.contains("ungültig") {
                    CARTESIA_PAUSE.store(now() + 6 * 3600, std::sync::atomic::Ordering::Relaxed);
                }
                *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = why.clone();
            }
        }
    }
    // Fish Audio direkt nach Cartesia, damit die PC-Stimme so selten wie möglich spricht
    if !free_only && settings.voice_engine != "kostenlos" && fish_usable(settings) {
        match speak_fish(settings, text).await {
            Ok(mp3) => return Ok((merke("Fish Audio", mp3), "audio/mpeg")),
            Err(e) => {
                why = e.to_string();
                if why.contains("ungültig") || why.contains("aufgebraucht") {
                    FISH_PAUSE.store(now() + 6 * 3600, std::sync::atomic::Ordering::Relaxed);
                }
                *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = why.clone();
            }
        }
    }
    if !free_only && eleven_usable(settings) {
        match speak(settings, text).await {
            Ok(mp3) => return Ok((merke("ElevenLabs", mp3), "audio/mpeg")),
            Err(e) => {
                why = e.to_string();
                maybe_pause(&why);
            }
        }
    }
    if gemini && gemini_on(settings) {
        match speak_gemini(settings, text).await {
            Ok(wav) => return Ok((merke("Google", wav), "audio/wav")),
            Err(e) => {
                log::warn!("Google-Stimme: {e}");
                *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = e.to_string();
            }
        }
    }
    if azure_on(settings) {
        match speak_azure(settings, text).await {
            Ok(mp3) => return Ok((merke("Azure", mp3), "audio/mpeg")),
            Err(e) => {
                log::warn!("Azure-Stimme: {e}");
                *LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = e.to_string();
            }
        }
    }
    crate::freistimme::speak(text).await.map(|w| (merke("PC-Stimme", w), "audio/wav")).map_err(|e| {
        if why.is_empty() { e } else { anyhow::anyhow!("{why} {e}") }
    })
}

/// Welche Stimme zuletzt wirklich gesprochen hat (Name, Uhrzeit) und wie viele Sätze je Stimme seit dem Start.
static GESPROCHEN: std::sync::Mutex<(String, String, Vec<(&'static str, u32)>)> = std::sync::Mutex::new((String::new(), String::new(), Vec::new()));

fn merke(name: &'static str, audio: Vec<u8>) -> Vec<u8> {
    let mut g = GESPROCHEN.lock().unwrap_or_else(|e| e.into_inner());
    g.0 = name.to_string();
    g.1 = chrono::Local::now().format("%H:%M").to_string();
    match g.2.iter_mut().find(|(n, _)| *n == name) {
        Some(e) => e.1 += 1,
        None => g.2.push((name, 1)),
    }
    audio
}

fn uhrzeit(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// Stand der Stimmen-Kette für die Einstellungen: welche Stimme eingerichtet, pausiert oder zuletzt aktiv war.
/// Zeigt nur, was das Programm wirklich weiß.
pub fn stand(s: &Settings) -> serde_json::Value {
    let g = GESPROCHEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let saetze = |n: &str| g.2.iter().find(|(x, _)| *x == n).map(|(_, c)| *c).unwrap_or(0);
    let nur_frei = s.voice_engine == "kostenlos";
    let pause = |p: &std::sync::atomic::AtomicI64| {
        let bis = p.load(std::sync::atomic::Ordering::Relaxed);
        if bis > now() { uhrzeit(bis) } else { String::new() }
    };
    let glied = |name: &str, eingerichtet: bool, aus: &str, pausiert: String, stimme: &str| {
        serde_json::json!({
            "name": name, "eingerichtet": eingerichtet, "aus_grund": aus, "pausiert_bis": pausiert,
            "fehler": "", "stimme": stimme, "saetze_heute": saetze(name),
        })
    };
    let aus = if nur_frei { "aus: „nur kostenlose Stimme“ ist eingestellt" } else { "" };
    let frei = crate::freistimme::status();
    serde_json::json!({
        "letzte": g.0,
        "letzte_zeit": g.1,
        "letzter_grund": LAST_PROBLEM.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        "kette": [
            glied("Cartesia", !s.cartesia_api_key.is_empty(), aus, pause(&CARTESIA_PAUSE), &s.cartesia_voice_id),
            glied("Fish Audio", !s.extra_text("fish_api_key").is_empty(), aus, pause(&FISH_PAUSE), &s.extra_text("fish_voice_id")),
            glied("ElevenLabs", !s.elevenlabs_api_key.is_empty(), aus, pause(&ELEVEN_PAUSE), &s.elevenlabs_voice_id),
            glied("Google", gemini_on(s), "", String::new(), &s.google_stimme),
            glied("Azure", azure_on(s), "", String::new(), &s.azure_voice),
            glied("PC-Stimme", true, if frei == "bereit" { "" } else { frei.as_str() }, String::new(), ""),
        ],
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
mod fish_tests {
    use super::*;

    #[test]
    fn fish_fehler_sind_verstaendlich() {
        assert!(fish_error(401, "").contains("ungültig"));
        assert!(fish_error(402, "").contains("aufgebraucht"));
        assert!(fish_error(400, r#"{"message":"insufficient balance"}"#).contains("aufgebraucht"));
        assert!(fish_error(500, "kaputt").starts_with("Fish-Audio-Fehler 500"));
        let mut s = Settings::default();
        assert!(!fish_usable(&s));
        s.extra.insert("fish_api_key".into(), serde_json::json!("abc"));
        assert!(fish_usable(&s));
        assert_eq!(stand(&s)["kette"][1]["name"], "Fish Audio");
        assert_eq!(stand(&s)["kette"][1]["eingerichtet"], true);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn google_limit_waits_as_long_as_google_says() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-08T23:10:00Z").unwrap().with_timezone(&chrono::Utc);
        let minute = r#"{"error":{"code":429,"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"37s"}]}}"#;
        assert_eq!(gemini_retry_secs(minute, now), 39);
        let day = r#"{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}"#;
        assert_eq!(gemini_retry_secs(day, now), (9 * 60 + 50) * 60);
        assert_eq!(gemini_retry_secs("{}", now), 60);
    }

    #[test]
    fn gemini_voice_becomes_wav() {
        use base64::Engine;
        let pcm = vec![0u8, 1, 2, 3];
        let v = serde_json::json!({"candidates": [{"content": {"parts": [{"inlineData": {
            "mimeType": "audio/L16;codec=pcm;rate=24000",
            "data": base64::engine::general_purpose::STANDARD.encode(&pcm)}}]}}]});
        let wav = gemini_audio(&v).unwrap();
        assert!(wav.starts_with(b"RIFF") && wav.len() == 48);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 24_000);
        let mut s = Settings::default();
        assert!(!gemini_on(&s));
        s.frei_google_key = "x".into();
        assert!(gemini_on(&s));
    }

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

    #[tokio::test]
    async fn key_check_catches_key_id() {
        assert!(check_eleven_key("").await.contains("Kein"));
        assert!(check_eleven_key("abc123keyid").await.contains("sk_"));
        assert_eq!(xml_escape("a<b & 'c'"), "a&lt;b &amp; &apos;c&apos;");
        let s = Settings { azure_speech_key: "k".into(), ..Default::default() };
        assert!(azure_on(&s) && !azure_on(&Settings::default()));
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
