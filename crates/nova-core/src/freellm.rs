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
