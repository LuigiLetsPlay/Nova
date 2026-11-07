//! Einstellungen. Liegen als settings.json im App-Ordner des Nutzers – nie im Repo.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Ein entfernter MCP-Server (z. B. Kalender, Spotify, Home Assistant), den Claude direkt benutzt.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct McpServer {
    pub name: String,
    pub url: String,
    /// Zugangsschlüssel (leer = keiner)
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub user_name: String,
    pub anthropic_api_key: String,
    pub model: String,
    /// low = schnelle Antworten, medium/high = gründlicher
    pub effort: String,
    /// Lehnt ein Modell ab, springt serverseitig ein anderes ein
    pub fallbacks: bool,

    /// "elevenlabs" = ElevenLabs, solange Credits da sind, danach automatisch die beste freie Stimme; "kostenlos" = nur die freie Stimme
    pub voice_engine: String,
    pub elevenlabs_api_key: String,
    /// Microsoft Azure Speech (Gratis-Stufe F0: 500.000 Zeichen Stimme und 5 Std. Spracherkennung pro Monat)
    pub azure_speech_key: String,
    /// Azure-Region des Speech-Dienstes, z. B. westeurope
    pub azure_speech_region: String,
    /// Azure-Stimme, z. B. de-DE-ConradNeural
    pub azure_voice: String,
    pub elevenlabs_voice_id: String,
    pub elevenlabs_model: String,
    pub stt_model: String,
    pub language: String,
    pub wake_word: String,
    /// "taste" = Leertaste/Klick zum Sprechen, "immer" = hört dauerhaft auf das Weckwort
    pub listen_mode: String,
    /// Nur auf seine eingelernte Stimme hören (Stimmabdruck am PC)
    pub voice_lock: bool,
    /// Nach einer Antwort kurz ohne Weckwort weiter zuhören (Nova prüft, ob er noch mit ihm redet)
    pub follow_up: bool,

    pub water_interval_min: i64,
    pub proactive_interval_min: i64,
    pub active_from: u32,
    pub active_to: u32,

    /// Token des eigenen Discord-Bots (discord.com/developers)
    pub discord_bot_token: String,
    /// Deine eigene Discord-ID (für den Handy-Modus; leer = Nova sucht dich per Namen)
    pub discord_user_id: String,
    /// Schlüssel der gekoppelten Nova-App auf dem Handy (leer = keine App gekoppelt)
    pub handy_token: String,
    /// Briefkasten-Server für die Fernverbindung Handy <-> PC (leer = nur Heimnetz)
    pub relay_url: String,

    /// FreeLLMAPI (lokaler Sammel-Zugang zu vielen kostenlosen KIs), z. B. http://127.0.0.1:31415
    pub freellm_url: String,
    /// Der „unified key“ aus FreeLLMAPI (freellmapi-…)
    pub freellm_key: String,
    /// "zuerst" = freie KIs antworten, Claude übernimmt Schweres; "helfer" = Claude antwortet und gibt Teilaufgaben ab; "aus"
    pub freellm_mode: String,

    /// Fertige MCP-Server, die Nova (über Claude) mitbenutzt
    pub mcp_servers: Vec<McpServer>,
    /// Arbeitsordner für das Video-Studio (leer = noch nicht festgelegt)
    pub video_ordner: String,

    /// Nova wohnt klein in der linken oberen Ecke eines Bildschirms (sonst normales Fenster)
    pub corner: bool,
    /// Welcher Bildschirm (1 = ganz links)
    pub corner_monitor: u32,
    /// Wo Nova am PC wohnt: "breit_unten" = unten auf dem breitesten Bildschirm (z. B. dem langen dritten),
    /// "ecke" = oben links auf `corner_monitor`
    pub home_place: String,

    /// Nova darf den Bildschirm sehen und Maus/Tastatur bedienen
    pub computer_use: bool,
    /// Neue, selbst geschriebene Fähigkeiten ohne Klick auf „Freigeben“ benutzen
    pub skills_auto_approve: bool,

    /// Programme, die Nova starten darf: Name -> Pfad/Befehl
    pub apps: BTreeMap<String, String>,
    /// Geräte für Wake-on-LAN: Name -> MAC-Adresse
    pub devices: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            user_name: "Varo".into(),
            anthropic_api_key: String::new(),
            model: "claude-opus-5-5".into(),
            effort: "low".into(),
            fallbacks: true,
            voice_engine: "elevenlabs".into(),
            elevenlabs_api_key: String::new(),
            azure_speech_key: String::new(),
            azure_speech_region: "westeurope".into(),
            azure_voice: "de-DE-ConradNeural".into(),
            // "Adam" – eine Standardstimme, die auch im Gratis-Tarif über die API geht
            elevenlabs_voice_id: "pNInz6obpgDQGcFmaJgB".into(),
            elevenlabs_model: "eleven_flash_v2_5".into(),
            stt_model: "scribe_v1".into(),
            language: "de".into(),
            wake_word: "nova".into(),
            listen_mode: "taste".into(),
            voice_lock: false,
            follow_up: true,
            discord_bot_token: String::new(),
            discord_user_id: String::new(),
            handy_token: String::new(),
            relay_url: crate::relay::DEFAULT_URL.into(),
            freellm_url: "http://127.0.0.1:31415".into(),
            freellm_key: String::new(),
            freellm_mode: "zuerst".into(),
            mcp_servers: vec![],
            video_ordner: String::new(),
            corner: true,
            corner_monitor: 2,
            home_place: "breit_unten".into(),
            computer_use: true,
            skills_auto_approve: false,
            water_interval_min: 60,
            proactive_interval_min: 45,
            active_from: 8,
            active_to: 23,
            apps: BTreeMap::new(),
            devices: BTreeMap::new(),
        }
    }
}

/// Was die Oberfläche sehen darf: Schlüssel werden nicht zurückgeschickt.
#[derive(Debug, Clone, Serialize)]
pub struct PublicSettings {
    #[serde(flatten)]
    pub settings: Settings,
    pub has_anthropic_key: bool,
    pub has_elevenlabs_key: bool,
    pub has_azure_key: bool,
    pub has_discord_token: bool,
    pub has_handy_app: bool,
    pub has_freellm_key: bool,
}

const MASK: &str = "gespeichert";

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn public(&self) -> PublicSettings {
        let mut s = self.clone();
        s.anthropic_api_key.clear();
        s.elevenlabs_api_key.clear();
        s.azure_speech_key.clear();
        s.discord_bot_token.clear();
        s.handy_token.clear();
        s.freellm_key.clear();
        for m in &mut s.mcp_servers {
            if !m.token.is_empty() {
                m.token = MASK.into();
            }
        }
        PublicSettings {
            settings: s,
            has_anthropic_key: !self.anthropic_api_key.is_empty(),
            has_elevenlabs_key: !self.elevenlabs_api_key.is_empty(),
            has_azure_key: !self.azure_speech_key.is_empty(),
            has_discord_token: !self.discord_bot_token.is_empty(),
            has_handy_app: !self.handy_token.is_empty(),
            has_freellm_key: !self.freellm_key.is_empty(),
        }
    }

    /// Übernimmt neue Einstellungen aus der Oberfläche. Leere Schlüsselfelder behalten den alten Wert.
    pub fn merge_from_ui(&self, mut incoming: Settings) -> Settings {
        if incoming.anthropic_api_key.trim().is_empty() {
            incoming.anthropic_api_key = self.anthropic_api_key.clone();
        }
        if incoming.elevenlabs_api_key.trim().is_empty() {
            incoming.elevenlabs_api_key = self.elevenlabs_api_key.clone();
        }
        if incoming.azure_speech_key.trim().is_empty() {
            incoming.azure_speech_key = self.azure_speech_key.clone();
        }
        incoming.azure_speech_key = incoming.azure_speech_key.trim().to_string();
        incoming.azure_speech_region = incoming.azure_speech_region.trim().to_lowercase().replace(' ', "");
        if incoming.discord_bot_token.trim().is_empty() {
            incoming.discord_bot_token = self.discord_bot_token.clone();
        }
        if incoming.freellm_key.trim().is_empty() {
            incoming.freellm_key = self.freellm_key.clone();
        }
        incoming.freellm_key = incoming.freellm_key.trim().to_string();
        incoming.freellm_url = incoming.freellm_url.trim().trim_end_matches('/').to_string();
        // Maskierte MCP-Schlüssel behalten ihren alten Wert
        for m in &mut incoming.mcp_servers {
            m.name = m.name.trim().to_string();
            m.url = m.url.trim().to_string();
            m.token = m.token.trim().to_string();
            if m.token == MASK {
                m.token = self.mcp_servers.iter().find(|o| o.name == m.name).map(|o| o.token.clone()).unwrap_or_default();
            }
        }
        incoming.mcp_servers.retain(|m| !m.name.is_empty() && m.url.starts_with("https://"));
        // Der Handy-Schlüssel wird nur beim Koppeln gesetzt, nie über die Oberfläche
        incoming.handy_token = self.handy_token.clone();
        incoming.discord_bot_token = incoming.discord_bot_token.trim().to_string();
        incoming.anthropic_api_key = incoming.anthropic_api_key.trim().to_string();
        incoming.elevenlabs_api_key = incoming.elevenlabs_api_key.trim().to_string();
        incoming
    }

    /// Ist FreeLLMAPI eingerichtet und eingeschaltet?
    pub fn freellm_on(&self) -> bool {
        self.freellm_mode != "aus" && !self.freellm_key.is_empty() && !self.freellm_url.is_empty()
    }

    /// Basis-URL mit /v1 (egal, ob der Nutzer es mit oder ohne eingetragen hat).
    pub fn freellm_base(&self) -> String {
        let u = self.freellm_url.trim().trim_end_matches('/');
        if u.ends_with("/v1") { u.to_string() } else { format!("{u}/v1") }
    }

    pub fn is_active_hour(&self, hour: u32) -> bool {
        if self.active_from <= self.active_to {
            self.active_from <= hour && hour < self.active_to
        } else {
            hour >= self.active_from || hour < self.active_to
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_tokens_stay_hidden_and_kept() {
        let old = Settings {
            mcp_servers: vec![McpServer { name: "k".into(), url: "https://x/mcp".into(), token: "geheim".into() }],
            ..Default::default()
        };
        let public = old.public();
        assert_eq!(public.settings.mcp_servers[0].token, MASK);
        let merged = old.merge_from_ui(public.settings.clone());
        assert_eq!(merged.mcp_servers[0].token, "geheim");
        let mut bad = public.settings;
        bad.mcp_servers[0].url = "http://unsicher".into();
        assert!(old.merge_from_ui(bad).mcp_servers.is_empty());
    }

    #[test]
    fn roundtrip_and_partial_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::write(&path, r#"{"user_name":"V","water_interval_min":30}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.user_name, "V");
        assert_eq!(s.model, "claude-opus-5-5");
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
    }

    #[test]
    fn keys_hidden_and_kept() {
        let old = Settings {
            anthropic_api_key: "sk-geheim".into(),
            ..Default::default()
        };
        let public = old.public();
        assert!(public.has_anthropic_key);
        assert!(serde_json::to_string(&public)
            .unwrap()
            .find("sk-geheim")
            .is_none());
        let merged = old.merge_from_ui(Settings {
            user_name: "X".into(),
            ..Default::default()
        });
        assert_eq!(merged.anthropic_api_key, "sk-geheim");
        assert_eq!(merged.user_name, "X");
    }

    #[test]
    fn active_hours() {
        let s = Settings::default();
        assert!(s.is_active_hour(8) && !s.is_active_hour(23) && !s.is_active_hour(3));
        let night = Settings {
            active_from: 20,
            active_to: 4,
            ..Default::default()
        };
        assert!(night.is_active_hour(22) && night.is_active_hour(2) && !night.is_active_hour(12));
    }
}
