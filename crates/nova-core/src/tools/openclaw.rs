//! Brücke zu OpenClaw (optional): Läuft auf seinem PC ein OpenClaw-Gateway, kann Nova ihm große Aufgaben geben.
//!
//! So wie bei VisionClaw (Brille + Gemini Live + OpenClaw): Nova hört, sieht und redet; OpenClaw arbeitet sich mit
//! seinen eigenen Fähigkeiten (ClawHub-Skills, Browser, Shell) durch längere Aufgaben. Angesprochen wird das
//! OpenAI-kompatible Gateway `POST /v1/chat/completions` (in OpenClaw erst einschalten:
//! `gateway.http.endpoints.chatCompletions.enabled = true`), mit `Authorization: Bearer <gateway.auth.token>`.
//! Das Werkzeug erscheint nur, wenn in den Einstellungen ein OpenClaw-Schlüssel steht.

use super::{arg_str, tool, Plugin, ToolError};
use crate::settings::Settings;
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use std::time::Duration;

pub const STANDARD_URL: &str = "http://127.0.0.1:18789";
/// Gleiche Sitzung über mehrere Aufträge (OpenClaw führt sie über das `user`-Feld weiter)
const SITZUNG: &str = "nova";

pub struct OpenClawPlugin {
    pub settings: Arc<RwLock<Settings>>,
}

/// (Adresse, Schlüssel) aus den Einstellungen. Adresse nur lokal oder https.
pub fn zugang(s: &Settings) -> Option<(String, String)> {
    let token = s.extra_text("openclaw_token");
    if token.is_empty() {
        return None;
    }
    let mut url = s.extra_text("openclaw_url");
    if url.is_empty() {
        url = STANDARD_URL.into();
    }
    let url = url.trim_end_matches('/').trim_end_matches("/v1/chat/completions").trim_end_matches('/').to_string();
    let lokal = ["http://127.0.0.1", "http://localhost", "http://[::1]"].iter().any(|p| url.starts_with(p));
    (lokal || url.starts_with("https://")).then_some((url, token))
}

/// Anfrage im OpenAI-Format.
pub fn anfrage(auftrag: &str, name: &str) -> Value {
    json!({
        "model": "openclaw",
        "user": SITZUNG,
        "messages": [
            {"role": "system", "content": format!(
                "Der Auftrag kommt von Nova, dem Sprachassistenten von {name} am selben PC. Erledige ihn selbstständig \
                 bis zum Ende und antworte danach auf Deutsch in höchstens drei kurzen Sätzen, was du getan hast \
                 (wird vorgelesen). Vor Senden, Kaufen oder endgültigem Löschen: nicht tun, sondern zurückfragen.")},
            {"role": "user", "content": auftrag}
        ]
    })
}

/// Antworttext aus der OpenAI-Antwort.
pub fn antwort_text(v: &Value) -> Option<String> {
    let t = v["choices"][0]["message"]["content"].as_str()?.trim().to_string();
    (!t.is_empty()).then_some(t)
}

impl OpenClawPlugin {
    fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait::async_trait]
impl Plugin for OpenClawPlugin {
    fn name(&self) -> &str {
        "openclaw"
    }

    fn tools(&self) -> Vec<Value> {
        if zugang(&self.settings()).is_none() {
            return vec![];
        }
        vec![tool(
            "openclaw_auftrag",
            "Gibt einen größeren Auftrag an OpenClaw auf seinem PC weiter (eigener KI-Agent mit vielen Fähigkeiten: \
             Webseiten bedienen, Dateien, E-Mails, Messenger, Programme, Skripte). Gut für lange Aufgaben mit vielen \
             Schritten, die du selbst nicht kannst. Kann ein paar Minuten dauern. Gibt OpenClaws Antwort zurück.",
            json!({"auftrag": {"type": "string", "description": "Der ganze Auftrag als klarer Satz mit allen Einzelheiten"}}),
            &["auftrag"],
        )]
    }

    fn handle(&self, _name: &str, _args: &Value) -> Result<String, ToolError> {
        Err(ToolError::new("OpenClaw geht nur asynchron"))
    }

    async fn handle_async(&self, name: &str, args: &Value) -> Result<String, ToolError> {
        if name != "openclaw_auftrag" {
            return Err(ToolError::new(format!("Unbekanntes Werkzeug {name}")));
        }
        let s = self.settings();
        let (url, token) = zugang(&s).ok_or_else(|| {
            ToolError::new("OpenClaw ist nicht eingerichtet (Einstellungen → Selbstständigkeit → OpenClaw).")
        })?;
        let auftrag = arg_str(args, "auftrag").ok_or_else(|| ToolError::new("auftrag fehlt"))?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .connect_timeout(Duration::from_secs(4))
            .build()
            .map_err(|e| ToolError::new(e.to_string()))?;
        let r = client
            .post(format!("{url}/v1/chat/completions"))
            .bearer_auth(&token)
            .json(&anfrage(auftrag, &s.user_name))
            .send()
            .await
            .map_err(|e| {
                ToolError::new(if e.is_connect() {
                    format!("OpenClaw antwortet nicht unter {url}. Läuft das OpenClaw-Gateway?")
                } else if e.is_timeout() {
                    "OpenClaw hat nach 10 Minuten noch nicht geantwortet.".into()
                } else {
                    format!("OpenClaw: {e}")
                })
            })?;
        let status = r.status();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if status.as_u16() == 404 || status.as_u16() == 405 {
            return Err(ToolError::new(
                "OpenClaw läuft, aber die Schnittstelle für Nova ist aus. In OpenClaw einschalten: \
                 gateway.http.endpoints.chatCompletions.enabled = true",
            ));
        }
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(ToolError::new("OpenClaw lehnt den Schlüssel ab (gateway.auth.token in Nova neu eintragen)."));
        }
        if !status.is_success() {
            let msg = v["error"]["message"].as_str().unwrap_or("").to_string();
            return Err(ToolError::new(format!("OpenClaw-Fehler {status}: {msg}")));
        }
        antwort_text(&v).ok_or_else(|| ToolError::new("OpenClaw hat leer geantwortet."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mit(url: &str, token: &str) -> Settings {
        let mut s = Settings::default();
        s.extra.insert("openclaw_url".into(), json!(url));
        s.extra.insert("openclaw_token".into(), json!(token));
        s
    }

    #[test]
    fn zugang_nur_lokal_oder_https() {
        assert_eq!(zugang(&mit("", "")), None);
        assert_eq!(zugang(&mit("", "t")), Some((STANDARD_URL.into(), "t".into())));
        assert_eq!(
            zugang(&mit("http://localhost:18789/v1/chat/completions", "t")),
            Some(("http://localhost:18789".into(), "t".into()))
        );
        assert_eq!(zugang(&mit("http://192.168.1.5:18789", "t")), None, "kein Klartext übers Netz");
        assert!(zugang(&mit("https://claw.example.org/", "t")).is_some());
        let p = OpenClawPlugin { settings: Arc::new(RwLock::new(mit("", ""))) };
        assert!(p.tools().is_empty(), "ohne Schlüssel kein Werkzeug");
    }

    #[test]
    fn anfrage_und_antwort() {
        let a = anfrage("räum Downloads auf", "Varo");
        assert_eq!(a["model"], "openclaw");
        assert_eq!(a["messages"][1]["content"], "räum Downloads auf");
        let v = json!({"choices": [{"message": {"role": "assistant", "content": " Erledigt. "}}]});
        assert_eq!(antwort_text(&v).as_deref(), Some("Erledigt."));
        assert_eq!(antwort_text(&json!({})), None);
    }
}
