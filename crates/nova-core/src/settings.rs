//! Einstellungen. Liegen als settings.json im App-Ordner des Nutzers – nie im Repo.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

fn wahr() -> bool { true }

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
    /// Google-Gemini-Stimme (kostenlos mit dem Google-AI-Studio-Schlüssel), z. B. Charon, Kore, Puck
    pub google_stimme: String,
    pub elevenlabs_voice_id: String,
    pub elevenlabs_model: String,
    /// Cartesia (Sonic): sehr schnelle Stimme mit Deutsch, kostenloser Einstieg mit begrenzten Credits
    pub cartesia_api_key: String,
    pub cartesia_voice_id: String,
    pub cartesia_model: String,
    pub stt_model: String,
    pub language: String,
    pub wake_word: String,
    /// "taste" = Leertaste/Klick zum Sprechen, "immer" = hört dauerhaft auf das Weckwort
    pub listen_mode: String,
    /// Nur auf seine eingelernte Stimme hören (Stimmabdruck am PC)
    pub voice_lock: bool,
    /// Nach einer Antwort kurz ohne Weckwort weiter zuhören (Nova prüft, ob er noch mit ihm redet)
    pub follow_up: bool,
    /// Zweimal schnippen weckt Nova (statt das Weckwort zu sagen)
    #[serde(default = "wahr")]
    pub snap_wake: bool,

    pub water_interval_min: i64,
    pub proactive_interval_min: i64,
    /// Nach so vielen Minuten ohne Maus/Tastatur erledigt Nova seine Hintergrund-Aufträge (0 = aus)
    pub leerlauf_minuten: i64,
    /// Wie schnell Nova den Mauszeiger führt, wenn er den PC aus dem Gespräch steuert: langsam | normal | schnell
    pub hand_tempo: String,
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
    /// Wie Nova an Claude kommt, wenn die freien KIs es nicht schaffen: "abo" = sein Claude-Abo über Claude Code am PC
    /// (kostet nichts extra; die bezahlte API nur, wenn er vorher „ja“ sagt), "api" = bezahlte API mit Guthaben.
    pub claude_zugang: String,
    /// Sein ChatGPT-Abo (über Codex am PC) als zweites starkes Modell nutzen
    pub chatgpt_abo: bool,
    /// Welches Abo zuerst, wenn es kostenlos nicht geht: "auto" (Nova entscheidet: ChatGPT vor Claude, weil er sein
    /// Claude-Kontingent für eigene Projekte braucht), "claude" oder "chatgpt". Ist eins im Limit, kommt das andere.
    /// (Bis 0.67.7 hieß das abo_zuerst; der alte Wert gilt absichtlich nicht weiter.)
    pub abo_reihe: String,
    /// Vor jedem Claude-Einsatz fragen (mit ungefähren Tokens). Aus, seit er am 1.1.2027 sagte, dass ihn das nervt.
    /// (Bis 0.67.7 claude_fragen, war von Haus aus an.)
    pub vor_claude_fragen: bool,
    /// Kostenlose KI-Schlüssel für das Handy, wenn der PC aus ist (Google AI Studio, Groq, OpenRouter)
    pub frei_google_key: String,
    pub frei_groq_key: String,
    pub frei_openrouter_key: String,

    /// Fertige MCP-Server, die Nova (über Claude) mitbenutzt
    pub mcp_servers: Vec<McpServer>,
    /// Arbeitsordner für das Video-Studio (leer = noch nicht festgelegt)
    pub video_ordner: String,

    /// Nova wohnt klein in der linken oberen Ecke eines Bildschirms (sonst normales Fenster)
    pub corner: bool,
    /// Welcher Bildschirm (1 = ganz links)
    pub corner_monitor: u32,
    /// Gmail-Adresse für Nova (lesen, und senden nur auf seinen Befehl)
    pub email_adresse: String,
    /// Google-App-Passwort (nicht das echte Passwort; jederzeit bei Google widerrufbar)
    pub email_app_passwort: String,
    /// Wo Nova am PC wohnt: "breit_unten" = unten auf dem breitesten Bildschirm (z. B. dem langen dritten),
    /// "ecke" = oben links auf `corner_monitor`
    pub home_place: String,
    /// Nova als kleiner Begleiter: runder Kopf mit zwei Augen unten links, verschiebbar, Sprechblase statt Fenster
    pub begleiter: bool,
    /// Wo er den Begleiter hingeschoben hat: linke untere Ecke in Bildschirm-Pixeln (leer = unten links auf dem Hauptbildschirm)
    pub begleiter_pos: Option<(i32, i32)>,

    /// Nova darf den Bildschirm sehen und Maus/Tastatur bedienen
    pub computer_use: bool,
    /// Neue, selbst geschriebene Fähigkeiten ohne Klick auf „Freigeben“ benutzen
    pub skills_auto_approve: bool,

    /// Programme, die Nova starten darf: Name -> Pfad/Befehl
    pub apps: BTreeMap<String, String>,
    /// Geräte für Wake-on-LAN: Name -> MAC-Adresse
    pub devices: BTreeMap<String, String>,

    /// OBS, VTube Studio und Stream-Titel (Twitch/YouTube)
    pub obs: ObsSettings,

    /// Alles, was dieser Kern (noch) nicht kennt, z. B. Einstellungen einer neueren oder älteren Version.
    /// Bleibt beim Speichern unverändert erhalten, damit nie ein Schlüssel verloren geht.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Sieht ein unbekannter Einstellungsname nach einem Geheimnis aus (Schlüssel, Token, Passwort)?
pub fn is_secret_name(name: &str) -> bool {
    let n = name.to_lowercase();
    ["key", "token", "passwort", "password", "secret", "schluessel"].iter().any(|w| n.contains(w))
}

/// Einstellungen für den Stream-Assistenten.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ObsSettings {
    /// obs-websocket (OBS: Werkzeuge -> WebSocket-Server-Einstellungen)
    pub url: String,
    pub passwort: String,
    /// Pfad zu obs64.exe
    pub pfad: String,
    /// Wo das OBS-Fenster hinkommt: Bildschirm (1 = ganz links) und Bereich (z. B. links-unten)
    pub bildschirm: u32,
    pub bereich: String,
    /// Szenen-Namen (ungefähr reicht, Nova sucht die passende)
    pub szene_start: String,
    pub szene_aufnahme: String,
    /// VTube Studio: Steam-App-ID und Zugang zur VTube-Studio-Schnittstelle
    pub vts_steam_id: String,
    pub vts_url: String,
    pub vts_token: String,
    /// Wo gestreamt wird: twitch, youtube oder beide
    pub plattform: String,
    pub twitch_client_id: String,
    pub twitch_token: String,
    pub twitch_refresh: String,
    pub youtube_client_id: String,
    pub youtube_client_secret: String,
    pub youtube_refresh: String,
    /// So sollen Titel und Beschreibung klingen
    pub stil: String,
    /// Die letzten Titel als Stil-Beispiele
    pub letzte_titel: Vec<String>,
    /// Chat-Wache: Spoiler zum Spiel aus dem Chat löschen
    pub spoiler_schutz: bool,
    /// Das Spiel, zu dem nichts verraten werden darf
    pub spoiler_spiel: String,
    /// `!nova …` im Chat beantworten
    pub chat_befehl: bool,
    /// „Clip das“: zusätzlich einen TikTok-Schnitt machen
    pub clip_tiktok: bool,
    /// Ordner für fertige TikTok-Clips
    pub clip_ordner: String,
    /// „Clip das“: auch einen Twitch-Clip anlegen
    pub twitch_clip: bool,
    /// Sein Twitch-Kanal (zum Mitlesen reicht der Name, ganz ohne Anmeldung)
    pub twitch_kanal: String,
    /// Einstellungen, die dieser Kern (noch) nicht kennt – bleiben beim Speichern erhalten
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

impl Default for ObsSettings {
    fn default() -> Self {
        Self {
            url: "ws://127.0.0.1:4455".into(),
            passwort: String::new(),
            pfad: r"C:\Program Files\obs-studio\bin\64bit\obs64.exe".into(),
            bildschirm: 2,
            bereich: "links-unten".into(),
            szene_start: "Starting".into(),
            szene_aufnahme: "Aufnahme".into(),
            vts_steam_id: "1325860".into(),
            vts_url: "ws://127.0.0.1:8001".into(),
            vts_token: String::new(),
            plattform: "beide".into(),
            twitch_client_id: String::new(),
            twitch_token: String::new(),
            twitch_refresh: String::new(),
            youtube_client_id: String::new(),
            youtube_client_secret: String::new(),
            youtube_refresh: String::new(),
            stil: "Locker, gehypt und ein bisschen frech, Gaming-Vibes. Titel kurz und knackig mit 2 bis 4 passenden, \
                   ausgefallenen Emojis oder Kaomojis (z. B. von emojidb.org). Beschreibung in kurzen Absätzen mit Emojis, \
                   worum es heute geht, und ein Gruß an den Chat."
                .into(),
            letzte_titel: vec![],
            spoiler_schutz: true,
            spoiler_spiel: "GTA 6".into(),
            chat_befehl: true,
            clip_tiktok: true,
            clip_ordner: String::new(),
            twitch_clip: true,
            twitch_kanal: String::new(),
            extra: Default::default(),
        }
    }
}

impl ObsSettings {
    fn secrets(&mut self) -> [&mut String; 6] {
        [
            &mut self.passwort,
            &mut self.vts_token,
            &mut self.twitch_token,
            &mut self.twitch_refresh,
            &mut self.youtube_client_secret,
            &mut self.youtube_refresh,
        ]
    }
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
            google_stimme: "Charon".into(),
            // "Adam" – eine Standardstimme, die auch im Gratis-Tarif über die API geht
            elevenlabs_voice_id: "pNInz6obpgDQGcFmaJgB".into(),
            elevenlabs_model: "eleven_flash_v2_5".into(),
            cartesia_api_key: String::new(),
            // deutsche Cartesia-Standardstimme (Sonic); über die Einstellungen änderbar
            cartesia_voice_id: "a0e99841-438c-4a64-b679-ae501e7d6091".into(),
            cartesia_model: "sonic-2".into(),
            stt_model: "scribe_v1".into(),
            language: "de".into(),
            wake_word: "nova".into(),
            listen_mode: "taste".into(),
            voice_lock: false,
            follow_up: true,
            snap_wake: true,
            discord_bot_token: String::new(),
            discord_user_id: String::new(),
            handy_token: String::new(),
            relay_url: crate::relay::DEFAULT_URL.into(),
            freellm_url: "http://127.0.0.1:31415".into(),
            freellm_key: String::new(),
            freellm_mode: "zuerst".into(),
            claude_zugang: "abo".into(),
            chatgpt_abo: true,
            abo_reihe: "auto".into(),
            vor_claude_fragen: false,
            frei_google_key: String::new(),
            frei_groq_key: String::new(),
            frei_openrouter_key: String::new(),
            mcp_servers: vec![],
            video_ordner: String::new(),
            corner: true,
            corner_monitor: 2,
            home_place: "breit_unten".into(),
            begleiter: true,
            begleiter_pos: None,
            email_adresse: String::new(),
            email_app_passwort: String::new(),
            computer_use: true,
            skills_auto_approve: false,
            water_interval_min: 60,
            proactive_interval_min: 45,
            leerlauf_minuten: 4,
            hand_tempo: "schnell".into(),
            active_from: 8,
            active_to: 23,
            apps: BTreeMap::new(),
            devices: BTreeMap::new(),
            obs: ObsSettings::default(),
            extra: BTreeMap::new(),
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
    pub has_cartesia_key: bool,
    pub has_azure_key: bool,
    pub has_discord_token: bool,
    pub has_handy_app: bool,
    pub has_freellm_key: bool,
}

const MASK: &str = "gespeichert";

impl Settings {
    pub fn load(path: &Path) -> Self {
        let raw = std::fs::read_to_string(path).ok();
        if let Some(r) = &raw {
            crate::wache::wache().datei_bekannt(path, r.as_bytes());
        }
        let mut s = match &raw {
            None => Settings::default(),
            Some(text) => Self::lesen_nachsichtig(text).unwrap_or_else(|| {
                // Gar nicht lesbar: die Datei beiseitelegen, damit ein späteres Speichern nichts überschreibt
                let _ = std::fs::copy(path, path.with_extension(format!("unlesbar-{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S"))));
                Settings::default()
            }),
        };
        // Einmalige Sicherung, bevor dieser Kern die Datei zum ersten Mal neu schreibt
        if raw.is_some() {
            let sicherung = path.with_extension("vor-neuem-kern.json");
            if !sicherung.exists() {
                let _ = std::fs::copy(path, sicherung);
            }
        }
        for v in s.all_secrets() {
            *v = crate::schutz::open_str(v);
        }
        s
    }

    /// Liest Einstellungen so, dass ein einzelnes unpassendes Feld (z. B. aus einer neueren Version) nicht alles
    /// kippt: Dieses Feld fällt auf den Standard zurück, alle anderen bleiben. None nur, wenn es gar kein JSON-Objekt ist.
    pub fn lesen_nachsichtig(text: &str) -> Option<Settings> {
        let text = text.trim_start_matches('\u{feff}');
        if let Ok(s) = serde_json::from_str::<Settings>(text) {
            return Some(s);
        }
        let roh: serde_json::Value = serde_json::from_str(text).ok()?;
        let roh = roh.as_object()?;
        let mut stand = serde_json::to_value(Settings::default()).ok()?;
        for (k, v) in roh {
            let alt = stand.get(k).cloned();
            stand[k.as_str()] = v.clone();
            if serde_json::from_value::<Settings>(stand.clone()).is_err() {
                // Eine Gruppe (z. B. „obs“ mit den Twitch-Zugängen): Feld für Feld übernehmen, damit ein einzelnes
                // unpassendes Feld nicht die ganze Gruppe zurücksetzt.
                if let (Some(serde_json::Value::Object(a)), serde_json::Value::Object(neu)) = (&alt, v) {
                    let mut gruppe = a.clone();
                    for (uk, uv) in neu {
                        let vorher = gruppe.insert(uk.clone(), uv.clone());
                        stand[k.as_str()] = serde_json::Value::Object(gruppe.clone());
                        if serde_json::from_value::<Settings>(stand.clone()).is_err() {
                            log::warn!("Einstellung „{k}.{uk}“ passt nicht zu diesem Kern und bleibt auf dem Standard.");
                            match vorher {
                                Some(w) => gruppe.insert(uk.clone(), w),
                                None => gruppe.remove(uk),
                            };
                        }
                    }
                    stand[k.as_str()] = serde_json::Value::Object(gruppe);
                    continue;
                }
                log::warn!("Einstellung „{k}“ passt nicht zu diesem Kern und bleibt auf dem Standard.");
                match alt {
                    Some(a) => stand[k.as_str()] = a,
                    None => {
                        stand.as_object_mut()?.remove(k);
                    }
                }
            }
        }
        serde_json::from_value(stand).ok()
    }

    /// Alle Schlüssel und Passwörter (werden auf der Platte verschlüsselt, siehe `schutz`).
    pub fn all_secrets(&mut self) -> Vec<&mut String> {
        let mut v: Vec<&mut String> = vec![
            &mut self.anthropic_api_key,
            &mut self.elevenlabs_api_key,
            &mut self.cartesia_api_key,
            &mut self.azure_speech_key,
            &mut self.discord_bot_token,
            &mut self.handy_token,
            &mut self.freellm_key,
            &mut self.email_app_passwort,
            &mut self.frei_google_key,
            &mut self.frei_groq_key,
            &mut self.frei_openrouter_key,
        ];
        v.extend(self.mcp_servers.iter_mut().map(|m| &mut m.token));
        v.extend(self.obs.secrets());
        // Schlüssel, die dieser Kern nicht als eigenes Feld führt (z. B. fish_api_key), genauso schützen
        for (k, w) in self.extra.iter_mut() {
            if is_secret_name(k) {
                if let serde_json::Value::String(t) = w {
                    v.push(t);
                }
            }
        }
        v
    }

    /// Alle Geheimnisse im Klartext (für die Wache: dürfen nie nach draußen gehen).
    pub fn secret_values(&self) -> Vec<String> {
        let mut c = self.clone();
        c.all_secrets().into_iter().map(|v| v.trim().to_string()).filter(|v| v.len() >= 12).collect()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut disk = self.clone();
        for v in disk.all_secrets() {
            *v = crate::schutz::seal_str(v);
        }
        let text = serde_json::to_string_pretty(&disk)?;
        // Erst der Wache sagen, dass diese Änderung von Nova selbst kommt
        crate::wache::wache().datei_bekannt(path, text.as_bytes());
        std::fs::write(path, text)?;
        Ok(())
    }

    pub fn public(&self) -> PublicSettings {
        let mut s = self.clone();
        s.anthropic_api_key.clear();
        s.elevenlabs_api_key.clear();
        s.cartesia_api_key.clear();
        s.azure_speech_key.clear();
        s.discord_bot_token.clear();
        s.handy_token.clear();
        s.freellm_key.clear();
        for v in [&mut s.email_app_passwort, &mut s.frei_google_key, &mut s.frei_groq_key, &mut s.frei_openrouter_key] {
            if !v.is_empty() {
                *v = MASK.into();
            }
        }
        for m in &mut s.mcp_servers {
            if !m.token.is_empty() {
                m.token = MASK.into();
            }
        }
        for v in s.obs.secrets() {
            if !v.is_empty() {
                *v = MASK.into();
            }
        }
        for (k, v) in s.extra.iter_mut() {
            if is_secret_name(k) && v.as_str().is_some_and(|t| !t.is_empty()) {
                *v = serde_json::Value::String(MASK.into());
            }
        }
        PublicSettings {
            settings: s,
            has_anthropic_key: !self.anthropic_api_key.is_empty(),
            has_elevenlabs_key: !self.elevenlabs_api_key.is_empty(),
            has_cartesia_key: !self.cartesia_api_key.is_empty(),
            has_azure_key: !self.azure_speech_key.is_empty(),
            has_discord_token: !self.discord_bot_token.is_empty(),
            has_handy_app: !self.handy_token.is_empty(),
            has_freellm_key: !self.freellm_key.is_empty(),
        }
    }

    /// Übernimmt neue Einstellungen aus der Oberfläche. Leere Schlüsselfelder behalten den alten Wert.
    pub fn merge_from_ui(&self, mut incoming: Settings) -> Settings {
        // Die Stelle des Begleiters merkt sich das Fenster selbst, die Oberfläche schickt sie nie mit
        incoming.begleiter_pos = self.begleiter_pos;
        if incoming.anthropic_api_key.trim().is_empty() {
            incoming.anthropic_api_key = self.anthropic_api_key.clone();
        }
        if incoming.elevenlabs_api_key.trim().is_empty() {
            incoming.elevenlabs_api_key = self.elevenlabs_api_key.clone();
        }
        if incoming.cartesia_api_key.trim().is_empty() || incoming.cartesia_api_key == MASK {
            incoming.cartesia_api_key = self.cartesia_api_key.clone();
        }
        incoming.cartesia_api_key = incoming.cartesia_api_key.trim().to_string();
        incoming.cartesia_voice_id = incoming.cartesia_voice_id.trim().to_string();
        if incoming.cartesia_voice_id.is_empty() { incoming.cartesia_voice_id = self.cartesia_voice_id.clone(); }
        if incoming.cartesia_model.trim().is_empty() { incoming.cartesia_model = "sonic-2".into(); }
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
        if incoming.email_app_passwort.trim().is_empty() || incoming.email_app_passwort == MASK {
            incoming.email_app_passwort = self.email_app_passwort.clone();
        }
        for (new, old) in [
            (&mut incoming.frei_google_key, &self.frei_google_key),
            (&mut incoming.frei_groq_key, &self.frei_groq_key),
            (&mut incoming.frei_openrouter_key, &self.frei_openrouter_key),
        ] {
            *new = new.trim().to_string();
            if new.is_empty() || new == MASK {
                *new = old.clone();
            }
        }
        incoming.email_adresse = incoming.email_adresse.trim().to_string();
        if !matches!(incoming.claude_zugang.as_str(), "abo" | "api") {
            incoming.claude_zugang = "abo".into();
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
        // Leere Stream-Felder bekommen wieder ihren Standard
        let d = ObsSettings::default();
        for (v, def) in [
            (&mut incoming.obs.url, d.url),
            (&mut incoming.obs.pfad, d.pfad),
            (&mut incoming.obs.bereich, d.bereich),
            (&mut incoming.obs.vts_url, d.vts_url),
            (&mut incoming.obs.vts_steam_id, d.vts_steam_id),
            (&mut incoming.obs.plattform, d.plattform),
            (&mut incoming.obs.stil, d.stil),
        ] {
            if v.trim().is_empty() {
                *v = def;
            }
        }
        if incoming.obs.bildschirm == 0 {
            incoming.obs.bildschirm = d.bildschirm;
        }
        // Stream-Schlüssel: leer oder maskiert = alten Wert behalten
        let mut old_obs = self.obs.clone();
        for (new, old) in incoming.obs.secrets().into_iter().zip(old_obs.secrets()) {
            *new = new.trim().to_string();
            if new.is_empty() || new == MASK {
                *new = old.clone();
            }
        }
        // Unbekannte Einstellungen: was die Oberfläche nicht mitschickt, bleibt; Geheimnisse bleiben, solange
        // nur die Maske oder nichts zurückkommt.
        for (k, alt) in &self.extra {
            match incoming.extra.get(k) {
                None => {
                    incoming.extra.insert(k.clone(), alt.clone());
                }
                Some(neu) if is_secret_name(k) && neu.as_str().is_some_and(|t| t.trim().is_empty() || t == MASK) => {
                    incoming.extra.insert(k.clone(), alt.clone());
                }
                _ => {}
            }
        }
        incoming
    }

    /// Ist FreeLLMAPI eingerichtet und eingeschaltet?
    pub fn freellm_on(&self) -> bool {
        self.freellm_mode != "aus" && !self.freellm_key.is_empty() && !self.freellm_url.is_empty()
    }

    /// Darf Nova die bezahlte Claude-API von sich aus benutzen?
    pub fn paid_api(&self) -> bool {
        self.claude_zugang == "api" && !self.anthropic_api_key.is_empty()
    }

    /// Basis-URL mit /v1 (egal, ob der Nutzer es mit oder ohne eingetragen hat).
    /// Text einer Einstellung, die dieser Kern nicht als eigenes Feld führt (z. B. `fish_api_key`). Fehlt sie: leer.
    pub fn extra_text(&self, name: &str) -> String {
        self.extra.get(name).and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
    }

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
    #[test]
    fn unknown_settings_survive_and_secrets_are_masked() {
        let alt: Settings = serde_json::from_str(r#"{"user_name":"Varo","fish_api_key":"geheim","barge_in":true}"#).unwrap();
        assert_eq!(alt.extra["barge_in"], serde_json::json!(true));
        let oeffentlich = serde_json::to_value(alt.public()).unwrap();
        assert_eq!(oeffentlich["fish_api_key"], serde_json::json!(MASK));
        assert_eq!(oeffentlich["barge_in"], serde_json::json!(true));
        // Die Oberfläche schickt die Maske zurück und lässt barge_in weg: beides bleibt wie vorher
        let mut ui: Settings = serde_json::from_value(oeffentlich).unwrap();
        ui.extra.remove("barge_in");
        let neu = alt.merge_from_ui(ui);
        assert_eq!(neu.extra["fish_api_key"], serde_json::json!("geheim"));
        assert_eq!(neu.extra["barge_in"], serde_json::json!(true));
        let text = serde_json::to_string(&neu).unwrap();
        assert!(text.contains("\"fish_api_key\":\"geheim\""));
    }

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
    fn obs_secrets_masked_and_kept() {
        let mut old = Settings::default();
        old.obs.passwort = "pw".into();
        old.obs.twitch_token = "tok".into();
        let public = old.public();
        assert_eq!(public.settings.obs.passwort, MASK);
        assert_eq!(public.settings.obs.vts_token, "");
        let merged = old.merge_from_ui(public.settings.clone());
        assert_eq!(merged.obs.passwort, "pw");
        assert_eq!(merged.obs.twitch_token, "tok");
        let mut neu = public.settings;
        neu.obs.passwort = " neu ".into();
        assert_eq!(old.merge_from_ui(neu).obs.passwort, "neu");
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

    #[test]
    fn ein_unpassendes_feld_kippt_nicht_alles() {
        // „effort“ als Zahl (falscher Typ) und ein neues Feld: Name, Schlüssel und Unbekanntes bleiben trotzdem
        let text = r#"{"user_name":"Varo","effort":5,"freellm_key":"abc","leerlauf_minuten":7,"neu_in_0_99":{"a":1},"fish_api_key":"fisch"}"#;
        let s = Settings::lesen_nachsichtig(text).unwrap();
        assert_eq!((s.user_name.as_str(), s.freellm_key.as_str(), s.leerlauf_minuten), ("Varo", "abc", 7));
        assert_eq!(s.effort, Settings::default().effort);
        assert_eq!(s.extra["neu_in_0_99"], serde_json::json!({"a": 1}));
        // In einer Gruppe: ein falsches Feld (Zahl statt Text) kostet nicht die Zugänge daneben
        let g = Settings::lesen_nachsichtig(r#"{"effort":5,"obs":{"twitch_token":"tok","twitch_kanal":"xvaro_x","url":7}}"#).unwrap();
        assert_eq!((g.obs.twitch_token.as_str(), g.obs.twitch_kanal.as_str()), ("tok", "xvaro_x"));
        assert_eq!(g.obs.url, Settings::default().obs.url);
        assert!(Settings::lesen_nachsichtig("kein json").is_none());
        assert!(Settings::lesen_nachsichtig("[1,2]").is_none());
        // Schlüssel in unbekannten Feldern gelten als Geheimnis (werden geschützt gespeichert und nie ausgeplaudert)
        let mut s = s;
        assert!(s.all_secrets().iter().any(|v| v.as_str() == "fisch"));
    }

    #[test]
    fn laden_sichert_die_alte_datei_einmal() {
        let d = std::env::temp_dir().join(format!("nova-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("settings.json");
        std::fs::write(&p, r#"{"user_name":"Varo","freellm_key":"abc"}"#).unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.freellm_key, "abc");
        let sicherung = d.join("settings.vor-neuem-kern.json");
        assert_eq!(std::fs::read_to_string(&sicherung).unwrap(), r#"{"user_name":"Varo","freellm_key":"abc"}"#);
        // Unlesbare Datei: beiseitegelegt statt später überschrieben
        std::fs::write(&p, "kaputt{").unwrap();
        assert_eq!(Settings::load(&p).user_name, Settings::default().user_name);
        assert!(std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("unlesbar-")));
        assert!(std::fs::read_to_string(&sicherung).unwrap().contains("abc"), "die erste Sicherung bleibt unangetastet");
    }
}
