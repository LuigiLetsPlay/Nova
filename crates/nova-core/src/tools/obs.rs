//! Stream-Assistent: OBS starten und steuern, VTube Studio starten, Stream-Titel setzen.
//!
//! Alles läuft ohne Maus über die lokalen Schnittstellen:
//! - OBS über obs-websocket v5 (ab OBS 28 eingebaut, Werkzeuge -> WebSocket-Server-Einstellungen)
//! - VTube Studio über seine Public API (Port 8001, einmal „Erlauben“ in VTube Studio klicken)
//! - Titel/Beschreibung über die Twitch- und YouTube-Schnittstellen (einmal anmelden per Code)

use super::{arg_str, tool, Plugin, ToolError};
use crate::settings::{ObsSettings, Settings};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Fenster und Programme auf dem PC (unter Windows in src-tauri umgesetzt).
pub trait Fenster: Send + Sync {
    /// Startet ein Programm (Pfad) oder öffnet einen Link (z. B. steam://…).
    fn starten(&self, ziel: &str, args: &[&str]) -> Result<(), String>;
    /// Gibt es ein sichtbares Fenster dieses Programms (Name der .exe ohne Endung, Teilwort reicht)?
    fn laeuft(&self, programm: &str) -> bool;
    /// Legt das Fenster eines Programms auf einen Bildschirm-Bereich.
    fn platzieren(&self, programm: &str, bildschirm: usize, bereich: &str) -> Result<String, String>;
}

// ---------- obs-websocket v5 ----------

/// Antwort auf die Anmelde-Aufgabe von OBS: base64(sha256(base64(sha256(passwort + salt)) + challenge)).
pub fn obs_auth(password: &str, salt: &str, challenge: &str) -> String {
    let secret = B64.encode(Sha256::digest(format!("{password}{salt}").as_bytes()));
    B64.encode(Sha256::digest(format!("{secret}{challenge}").as_bytes()))
}

async fn recv_json(ws: &mut Ws) -> Result<Value, String> {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(t))) => return serde_json::from_str(&t).map_err(|e| e.to_string()),
            Some(Ok(Message::Close(frame))) => {
                let (code, reason) = frame.map(|f| (u16::from(f.code), f.reason.to_string())).unwrap_or((0, String::new()));
                return Err(match code {
                    4009 => "OBS lehnt das Passwort ab. Trag das Passwort aus OBS (Werkzeuge -> WebSocket-Server-Einstellungen) \
                             in Novas Einstellungen unter „Stream & OBS“ ein."
                        .into(),
                    _ => format!("Verbindung beendet ({code} {reason})"),
                });
            }
            Some(Ok(_)) => continue,
            Some(Err(e)) => return Err(e.to_string()),
            None => return Err("Verbindung beendet".into()),
        }
    }
}

async fn send_json(ws: &mut Ws, v: &Value) -> Result<(), String> {
    ws.send(Message::Text(v.to_string())).await.map_err(|e| e.to_string())
}

async fn open_ws(url: &str) -> Result<Ws, String> {
    match tokio::time::timeout(Duration::from_secs(4), tokio_tungstenite::connect_async(url)).await {
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("keine Antwort".into()),
    }
}

pub struct Obs {
    ws: Ws,
    next: u64,
}

impl Obs {
    pub async fn connect(url: &str, password: &str) -> Result<Self, String> {
        let mut ws = open_ws(url).await?;
        let hello = tokio::time::timeout(Duration::from_secs(4), recv_json(&mut ws))
            .await
            .map_err(|_| "OBS antwortet nicht".to_string())??;
        let mut d = json!({"rpcVersion": 1, "eventSubscriptions": 0});
        if let Some(a) = hello["d"].get("authentication") {
            if password.is_empty() {
                return Err("OBS verlangt ein Passwort. Trag es in Novas Einstellungen unter „Stream & OBS“ ein \
                            (in OBS: Werkzeuge -> WebSocket-Server-Einstellungen -> Verbindungsinfo anzeigen)."
                    .into());
            }
            d["authentication"] = json!(obs_auth(
                password,
                a["salt"].as_str().unwrap_or_default(),
                a["challenge"].as_str().unwrap_or_default()
            ));
        }
        send_json(&mut ws, &json!({"op": 1, "d": d})).await?;
        let ident = recv_json(&mut ws).await?;
        if ident["op"] != 2 {
            return Err("OBS hat die Anmeldung nicht bestätigt".into());
        }
        Ok(Self { ws, next: 0 })
    }

    pub async fn call(&mut self, request: &str, data: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next.to_string();
        let mut d = json!({"requestType": request, "requestId": id});
        if !data.is_null() {
            d["requestData"] = data;
        }
        send_json(&mut self.ws, &json!({"op": 6, "d": d})).await?;
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(8), recv_json(&mut self.ws))
                .await
                .map_err(|_| format!("OBS antwortet nicht auf {request}"))??;
            if msg["op"] != 7 || msg["d"]["requestId"] != id.as_str() {
                continue;
            }
            let st = &msg["d"]["requestStatus"];
            if st["result"] == true {
                return Ok(msg["d"].get("responseData").cloned().unwrap_or(Value::Null));
            }
            return Err(format!(
                "OBS: {} ({})",
                st["comment"].as_str().unwrap_or("Fehler"),
                st["code"].as_i64().unwrap_or(0)
            ));
        }
    }
}

// ---------- VTube Studio Public API ----------

const VTS_PLUGIN: &str = "Nova";
const VTS_DEV: &str = "varo";

pub struct Vts {
    ws: Ws,
}

impl Vts {
    pub async fn connect(url: &str) -> Result<Self, String> {
        Ok(Self { ws: open_ws(url).await? })
    }

    pub async fn call(&mut self, kind: &str, data: Value, wait: Duration) -> Result<Value, String> {
        let msg = json!({
            "apiName": "VTubeStudioPublicAPI", "apiVersion": "1.0", "requestID": kind,
            "messageType": kind, "data": data
        });
        send_json(&mut self.ws, &msg).await?;
        loop {
            let r = tokio::time::timeout(wait, recv_json(&mut self.ws))
                .await
                .map_err(|_| format!("VTube Studio antwortet nicht auf {kind}"))??;
            if r["requestID"] != kind {
                continue;
            }
            if r["messageType"] == "APIError" {
                return Err(format!("VTube Studio: {}", r["data"]["message"].as_str().unwrap_or("Fehler")));
            }
            return Ok(r["data"].clone());
        }
    }

    /// Meldet Nova an. Ohne Schlüssel fragt VTube Studio einmal nach („Erlauben“ klicken).
    /// Gibt den (evtl. neuen) Schlüssel zurück.
    pub async fn login(&mut self, token: &str) -> Result<String, String> {
        let ident = json!({"pluginName": VTS_PLUGIN, "pluginDeveloper": VTS_DEV});
        if !token.is_empty() {
            let mut d = ident.clone();
            d["authenticationToken"] = json!(token);
            if self.call("AuthenticationRequest", d, Duration::from_secs(5)).await?["authenticated"] == true {
                return Ok(token.to_string());
            }
        }
        let t = self
            .call("AuthenticationTokenRequest", ident.clone(), Duration::from_secs(60))
            .await
            .map_err(|e| format!("{e} (in VTube Studio „Erlauben“ klicken)"))?;
        let token = t["authenticationToken"].as_str().ok_or("VTube Studio hat keinen Schlüssel geschickt")?.to_string();
        let mut d = ident;
        d["authenticationToken"] = json!(token);
        self.call("AuthenticationRequest", d, Duration::from_secs(5)).await?;
        Ok(token)
    }
}

// ---------- Hilfen ----------

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Sucht eine Szene: genau, dann als Teilwort, dann über bekannte Ersatzwörter.
pub fn find_scene(scenes: &[String], wanted: &str) -> Option<String> {
    let w = norm(wanted);
    if w.is_empty() {
        return None;
    }
    if let Some(s) = scenes.iter().find(|s| norm(s) == w) {
        return Some(s.clone());
    }
    if let Some(s) = scenes.iter().find(|s| norm(s).contains(&w) || (norm(s).len() >= 4 && w.contains(&norm(s)))) {
        return Some(s.clone());
    }
    let groups: &[&[&str]] = &[
        &["start", "starting", "beginnt", "gleichgehtslos", "intro", "warten"],
        &["aufnahme", "record", "recording", "aufnehmen", "rec"],
        &["pause", "brb", "gleichzurück", "break"],
        &["ende", "ending", "outro", "end"],
        &["game", "gaming", "spiel", "ingame", "main"],
    ];
    for g in groups {
        if g.iter().any(|k| w.contains(k)) {
            if let Some(s) = scenes.iter().find(|s| g.iter().any(|k| norm(s).contains(k))) {
                return Some(s.clone());
            }
        }
    }
    None
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

const SCENE_ROLES: &str = "Szenen";

pub struct ObsPlugin {
    pub settings: Arc<RwLock<Settings>>,
    pub settings_path: PathBuf,
    pub fenster: Arc<dyn Fenster>,
    pub client: reqwest::Client,
}

impl ObsPlugin {
    pub fn new(settings: Arc<RwLock<Settings>>, settings_path: PathBuf, fenster: Arc<dyn Fenster>) -> Self {
        Self {
            settings,
            settings_path,
            fenster,
            client: reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap_or_default(),
        }
    }

    fn cfg(&self) -> ObsSettings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).obs.clone()
    }

    fn save(&self, change: impl FnOnce(&mut ObsSettings)) {
        let snapshot = {
            let mut s = self.settings.write().unwrap_or_else(|e| e.into_inner());
            change(&mut s.obs);
            s.clone()
        };
        let _ = snapshot.save(&self.settings_path);
    }

    async fn obs(&self) -> Result<Obs, ToolError> {
        let c = self.cfg();
        Obs::connect(&c.url, &c.passwort).await.map_err(|e| {
            ToolError::new(if e.contains("Passwort") {
                e
            } else {
                format!(
                    "OBS ist nicht erreichbar ({e}). Läuft OBS? Wenn ja: in OBS unter Werkzeuge -> WebSocket-Server-Einstellungen \
                     „WebSocket-Server aktivieren“ einschalten (Port 4455)."
                )
            })
        })
    }

    async fn scenes(obs: &mut Obs) -> Result<(Vec<String>, String), ToolError> {
        let r = obs.call("GetSceneList", Value::Null).await.map_err(ToolError::new)?;
        let mut list: Vec<String> =
            r["scenes"].as_array().into_iter().flatten().filter_map(|s| s["sceneName"].as_str().map(String::from)).collect();
        list.reverse(); // OBS liefert die Liste von unten nach oben
        let current = r["currentProgramSceneName"].as_str().unwrap_or_default().to_string();
        Ok((list, current))
    }

    async fn switch(&self, obs: &mut Obs, wanted: &str) -> Result<String, ToolError> {
        let (list, _) = Self::scenes(obs).await?;
        let Some(scene) = find_scene(&list, wanted) else {
            return Err(ToolError::new(format!(
                "Keine Szene passt zu „{wanted}“. {SCENE_ROLES}: {}. Frag ihn, welche gemeint ist.",
                list.join(", ")
            )));
        };
        obs.call("SetCurrentProgramScene", json!({"sceneName": scene})).await.map_err(ToolError::new)?;
        Ok(scene)
    }

    async fn start_obs(&self) -> Result<String, ToolError> {
        let c = self.cfg();
        let mut notes = vec![];
        let started = if self.fenster.laeuft("obs64") || self.obs().await.is_ok() {
            notes.push("OBS lief schon.".to_string());
            false
        } else {
            let path = {
                let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
                s.apps.iter().find(|(k, _)| k.to_lowercase() == "obs").map(|(_, v)| v.clone()).unwrap_or(c.pfad.clone())
            };
            self.fenster
                .starten(&path, &["--disable-shutdown-check"])
                .map_err(|e| ToolError::new(format!("OBS ließ sich nicht starten ({e}). Pfad in den Einstellungen: {path}")))?;
            true
        };
        // Warten, bis OBS bereit ist (Fenster da und WebSocket antwortet)
        let mut obs = None;
        for _ in 0..30 {
            if let Ok(o) = self.obs().await {
                obs = Some(o);
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        for _ in 0..10 {
            if self.fenster.laeuft("obs64") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        match self.fenster.platzieren("obs64", c.bildschirm as usize, &c.bereich) {
            Ok(m) => notes.push(m),
            Err(e) => notes.push(format!("Fenster nicht verschoben: {e}")),
        }
        let Some(mut obs) = obs else {
            let e = self.obs().await.err().map(|e| e.0).unwrap_or_default();
            return Ok(format!(
                "{}OBS ist offen, aber die Steuerung klappt noch nicht: {e}",
                if started { "OBS gestartet. " } else { "" }
            ));
        };
        let (list, current) = Self::scenes(&mut obs).await?;
        Ok(format!(
            "{}{} {SCENE_ROLES}: {} (aktiv: {current}).\nJetzt fragen: „Stream oder Aufnahme?“ Danach obs_modus.",
            if started { "OBS gestartet. " } else { "" },
            notes.join(" "),
            list.join(", ")
        ))
    }

    /// Prüft, ob alles bereit ist: Szene, Quellen, Mikro, Speicherplatz, Leistung.
    async fn check(&self, obs: &mut Obs) -> Result<String, ToolError> {
        let mut out = vec![];
        let mut warn = vec![];
        let (_, current) = Self::scenes(obs).await?;
        out.push(format!("Szene: {current}"));
        if let Ok(items) = obs.call("GetSceneItemList", json!({"sceneName": current})).await {
            let all = items["sceneItems"].as_array().cloned().unwrap_or_default();
            let off: Vec<String> = all
                .iter()
                .filter(|i| i["sceneItemEnabled"] == false)
                .filter_map(|i| i["sourceName"].as_str().map(String::from))
                .collect();
            out.push(format!("{} Quellen, ausgeblendet: {}", all.len(), if off.is_empty() { "keine".into() } else { off.join(", ") }));
        }
        if let Ok(inputs) = obs.call("GetInputList", Value::Null).await {
            for i in inputs["inputs"].as_array().into_iter().flatten() {
                let kind = i["inputKind"].as_str().unwrap_or_default();
                let name = i["inputName"].as_str().unwrap_or_default();
                if !(kind.contains("input_capture") || kind.contains("output_capture")) {
                    continue;
                }
                if let Ok(m) = obs.call("GetInputMute", json!({"inputName": name})).await {
                    if m["inputMuted"] == true {
                        warn.push(format!("{name} ist stumm"));
                    } else {
                        out.push(format!("{name}: an"));
                    }
                }
            }
        }
        if let Ok(st) = obs.call("GetStats", Value::Null).await {
            let disk = st["availableDiskSpace"].as_f64().unwrap_or(0.0) / 1024.0;
            out.push(format!(
                "CPU {:.0} %, {:.0} FPS, frei {:.0} GB",
                st["cpuUsage"].as_f64().unwrap_or(0.0),
                st["activeFps"].as_f64().unwrap_or(0.0),
                disk
            ));
            if disk > 0.0 && disk < 20.0 {
                warn.push(format!("nur noch {disk:.0} GB frei"));
            }
            let skipped = st["outputSkippedFrames"].as_i64().unwrap_or(0) + st["renderSkippedFrames"].as_i64().unwrap_or(0);
            if skipped > 100 {
                warn.push(format!("{skipped} Bilder verloren (Leistung)"));
            }
        }
        if let Ok(d) = obs.call("GetRecordDirectory", Value::Null).await {
            out.push(format!("Aufnahmen landen in {}", d["recordDirectory"].as_str().unwrap_or("?")));
        }
        if let Ok(v) = obs.call("GetVideoSettings", Value::Null).await {
            let fps = v["fpsNumerator"].as_f64().unwrap_or(0.0) / v["fpsDenominator"].as_f64().unwrap_or(1.0).max(1.0);
            out.push(format!("Ausgabe {}x{} @ {fps:.0}", v["outputWidth"], v["outputHeight"]));
        }
        for (req, key, label) in [("GetStreamStatus", "outputActive", "Stream läuft"), ("GetRecordStatus", "outputActive", "Aufnahme läuft")] {
            if obs.call(req, Value::Null).await.map(|r| r[key] == true).unwrap_or(false) {
                out.push(label.into());
            }
        }
        Ok(format!(
            "{}\n{}",
            out.join("\n"),
            if warn.is_empty() { "Alles bereit.".into() } else { format!("Achtung: {}", warn.join("; ")) }
        ))
    }

    async fn vtuber(&self) -> Result<String, ToolError> {
        let c = self.cfg();
        let mut notes = vec![];
        if !self.fenster.laeuft("vtube") {
            self.fenster
                .starten(&format!("steam://rungameid/{}", c.vts_steam_id), &[])
                .map_err(|e| ToolError::new(format!("Steam ließ sich nicht öffnen: {e}")))?;
            notes.push("VTube Studio wird über Steam gestartet.".to_string());
        }
        // Auf die Schnittstelle von VTube Studio warten (startet nach ein paar Sekunden)
        let mut vts = None;
        for _ in 0..45 {
            if let Ok(v) = Vts::connect(&c.vts_url).await {
                vts = Some(v);
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let Some(mut vts) = vts else {
            notes.push(
                "Die VTube-Studio-Schnittstelle antwortet nicht. In VTube Studio: Einstellungen -> „Plugins/API starten“ \
                 einschalten (Port 8001). Bis dahin die Kamera mit fenster_elemente/element_bedienen (ohne Maus) oder \
                 Bildschirmsteuerung einschalten: Einstellungen (Zahnrad) -> Kamera -> Kamera starten."
                    .into(),
            );
            return Ok(notes.join(" "));
        };
        match vts.login(&c.vts_token).await {
            Ok(t) => {
                if t != c.vts_token {
                    self.save(|o| o.vts_token = t);
                }
            }
            Err(e) => {
                notes.push(e);
                return Ok(notes.join(" "));
            }
        }
        // Kurz warten, ob die Kamera ein Gesicht sieht (dann läuft sie)
        let mut found = false;
        for _ in 0..6 {
            if vts.call("FaceFoundRequest", json!({}), Duration::from_secs(5)).await.map(|d| d["found"] == true).unwrap_or(false) {
                found = true;
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        if found {
            notes.push("VTube Studio läuft, die Kamera erkennt sein Gesicht.".into());
        } else {
            notes.push(
                "VTube Studio läuft, aber die Kamera sieht noch kein Gesicht. Kamera einschalten: im VTube-Studio-Fenster \
                 Einstellungen (Zahnrad) -> Kamera-Tab -> Kamera starten. Erst fenster_elemente/element_bedienen \
                 versuchen (keine Maus); klappt das nicht, Bildschirmsteuerung nutzen (er spielt jetzt noch nicht). \
                 Danach nochmal vtuber_starten zum Prüfen."
                    .into(),
            );
        }
        Ok(notes.join(" "))
    }

    // ---------- Twitch ----------

    async fn twitch_refresh(&self) -> Result<String, ToolError> {
        let c = self.cfg();
        if c.twitch_refresh.is_empty() {
            return Err(ToolError::new("Twitch ist nicht verbunden. Erst stream_konto_verbinden mit plattform twitch."));
        }
        let r: Value = self
            .client
            .post("https://id.twitch.tv/oauth2/token")
            .form(&[("client_id", c.twitch_client_id.as_str()), ("grant_type", "refresh_token"), ("refresh_token", c.twitch_refresh.as_str())])
            .send()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?
            .json()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?;
        let tok = r["access_token"].as_str().ok_or_else(|| ToolError::new("Twitch-Anmeldung abgelaufen. Nochmal stream_konto_verbinden."))?;
        let refresh = r["refresh_token"].as_str().unwrap_or(&c.twitch_refresh).to_string();
        let tok = tok.to_string();
        let t2 = tok.clone();
        self.save(move |o| {
            o.twitch_token = t2;
            o.twitch_refresh = refresh;
        });
        Ok(tok)
    }

    async fn twitch(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, ToolError> {
        let c = self.cfg();
        let mut token = c.twitch_token.clone();
        for attempt in 0..2 {
            let mut req = self
                .client
                .request(method.clone(), format!("https://api.twitch.tv/helix/{path}"))
                .bearer_auth(&token)
                .header("Client-Id", &c.twitch_client_id);
            if let Some(b) = &body {
                req = req.json(b);
            }
            let resp = req.send().await.map_err(|e| ToolError::new(e.to_string()))?;
            let status = resp.status();
            if status.as_u16() == 401 && attempt == 0 {
                token = self.twitch_refresh().await?;
                continue;
            }
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(ToolError::new(format!("Twitch {status}: {}", cut(&text, 300))));
            }
            return Ok(serde_json::from_str(&text).unwrap_or(Value::Null));
        }
        Err(ToolError::new("Twitch-Anmeldung klappt nicht"))
    }

    async fn twitch_set(&self, title: &str, game: Option<&str>, tags: &[String]) -> Result<String, ToolError> {
        if self.cfg().twitch_token.is_empty() {
            return Err(ToolError::new("Twitch ist nicht verbunden. Erst stream_konto_verbinden mit plattform twitch."));
        }
        let me = self.twitch(reqwest::Method::GET, "users", None).await?;
        let id = me["data"][0]["id"].as_str().ok_or_else(|| ToolError::new("Twitch-Konto nicht gefunden"))?.to_string();
        let mut body = json!({"title": cut(title, 140)});
        let mut extra = String::new();
        if let Some(g) = game {
            let url = format!("games?name={}", urlencode(g));
            if let Some(gid) = self.twitch(reqwest::Method::GET, &url, None).await?["data"][0]["id"].as_str() {
                body["game_id"] = json!(gid);
                extra.push_str(&format!(", Kategorie {g}"));
            } else {
                extra.push_str(&format!(", Kategorie „{g}“ nicht gefunden"));
            }
        }
        if !tags.is_empty() {
            // Twitch-Tags: max. 10, ohne Leerzeichen/Sonderzeichen, max. 25 Zeichen
            let clean: Vec<String> = tags
                .iter()
                .map(|t| cut(&t.chars().filter(|c| c.is_alphanumeric()).collect::<String>(), 25))
                .filter(|t| !t.is_empty())
                .take(10)
                .collect();
            body["tags"] = json!(clean);
        }
        self.twitch(reqwest::Method::PATCH, &format!("channels?broadcaster_id={id}"), Some(body)).await?;
        Ok(format!("Twitch: Titel gesetzt{extra}."))
    }

    // ---------- YouTube ----------

    async fn youtube_token(&self) -> Result<String, ToolError> {
        let c = self.cfg();
        if c.youtube_refresh.is_empty() {
            return Err(ToolError::new("YouTube ist nicht verbunden. Erst stream_konto_verbinden mit plattform youtube."));
        }
        let r: Value = self
            .client
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("client_id", c.youtube_client_id.as_str()),
                ("client_secret", c.youtube_client_secret.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", c.youtube_refresh.as_str()),
            ])
            .send()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?
            .json()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?;
        r["access_token"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| ToolError::new("YouTube-Anmeldung abgelaufen. Nochmal stream_konto_verbinden."))
    }

    /// Der laufende oder als Nächstes geplante Livestream auf YouTube.
    async fn youtube_broadcast(&self, token: &str) -> Result<Value, ToolError> {
        let list: Value = self
            .client
            .get("https://www.googleapis.com/youtube/v3/liveBroadcasts?part=snippet,status&mine=true&broadcastType=all&maxResults=20")
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?
            .json()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?;
        if let Some(e) = list.get("error") {
            return Err(ToolError::new(format!("YouTube: {}", e["message"].as_str().unwrap_or("Fehler"))));
        }
        let items = list["items"].as_array().cloned().unwrap_or_default();
        let pick = ["live", "testing", "ready", "created"]
            .iter()
            .find_map(|st| items.iter().find(|b| b["status"]["lifeCycleStatus"] == *st))
            .ok_or_else(|| {
                ToolError::new("Auf YouTube ist kein Livestream angelegt oder geplant. In YouTube Studio einmal „Live gehen“ öffnen, dann nochmal.")
            })?;
        Ok(pick.clone())
    }

    async fn youtube_set(&self, title: &str, description: Option<&str>) -> Result<String, ToolError> {
        let token = self.youtube_token().await?;
        let pick = self.youtube_broadcast(&token).await?;
        let mut snippet = json!({
            "title": cut(title, 100),
            "description": description.map(|d| cut(d, 5000)).unwrap_or_else(|| pick["snippet"]["description"].as_str().unwrap_or_default().to_string()),
            "scheduledStartTime": pick["snippet"]["scheduledStartTime"].clone(),
        });
        if snippet["scheduledStartTime"].is_null() {
            snippet["scheduledStartTime"] = json!(chrono::Utc::now().to_rfc3339());
        }
        let resp = self
            .client
            .put("https://www.googleapis.com/youtube/v3/liveBroadcasts?part=snippet")
            .bearer_auth(&token)
            .json(&json!({"id": pick["id"], "snippet": snippet}))
            .send()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?;
        if !resp.status().is_success() {
            let t = resp.text().await.unwrap_or_default();
            return Err(ToolError::new(format!("YouTube: {}", cut(&t, 300))));
        }
        Ok(format!("YouTube: Titel{} gesetzt.", if description.is_some() { " und Beschreibung" } else { "" }))
    }

    // ---------- Chat (als er, ohne Maus) ----------

    async fn twitch_chat(&self, text: &str) -> Result<String, ToolError> {
        if self.cfg().twitch_token.is_empty() {
            return Err(ToolError::new("Twitch ist nicht verbunden. Erst stream_konto_verbinden mit plattform twitch."));
        }
        let me = self.twitch(reqwest::Method::GET, "users", None).await?;
        let id = me["data"][0]["id"].as_str().ok_or_else(|| ToolError::new("Twitch-Konto nicht gefunden"))?.to_string();
        let body = json!({"broadcaster_id": id, "sender_id": id, "message": cut(text, 500)});
        let r = self.twitch(reqwest::Method::POST, "chat/messages", Some(body)).await.map_err(|e| {
            if e.0.contains("401") || e.0.contains("403") {
                ToolError::new(format!(
                    "{} Vermutlich fehlt das Recht zum Schreiben (ältere Anmeldung): einmal neu stream_konto_verbinden mit plattform twitch.",
                    e.0
                ))
            } else {
                e
            }
        })?;
        let d = &r["data"][0];
        if d["is_sent"] == false {
            return Err(ToolError::new(format!(
                "Twitch hat die Nachricht nicht angenommen: {}",
                d["drop_reason"]["message"].as_str().unwrap_or("unbekannt")
            )));
        }
        Ok("Im Twitch-Chat gepostet.".into())
    }

    async fn youtube_chat(&self, text: &str) -> Result<String, ToolError> {
        let token = self.youtube_token().await?;
        let b = self.youtube_broadcast(&token).await?;
        let chat = b["snippet"]["liveChatId"].as_str().ok_or_else(|| ToolError::new("Dieser YouTube-Stream hat keinen Live-Chat."))?;
        let resp = self
            .client
            .post("https://www.googleapis.com/youtube/v3/liveChat/messages?part=snippet")
            .bearer_auth(&token)
            .json(&json!({"snippet": {"liveChatId": chat, "type": "textMessageEvent", "textMessageDetails": {"messageText": cut(text, 200)}}}))
            .send()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?;
        if !resp.status().is_success() {
            let t = resp.text().await.unwrap_or_default();
            return Err(ToolError::new(format!("YouTube-Chat: {}", cut(&t, 300))));
        }
        Ok("Im YouTube-Chat gepostet.".into())
    }

    // ---------- Anmelden per Code (Device Flow) ----------

    async fn connect_account(&self, platform: &str) -> Result<String, ToolError> {
        let c = self.cfg();
        let (code_url, token_url, form, secret): (&str, &str, Vec<(&'static str, String)>, Option<String>) = match platform {
            "twitch" => {
                if c.twitch_client_id.is_empty() {
                    return Err(ToolError::new(
                        "Für Twitch fehlt die Client-ID. Einmalig: dev.twitch.tv/console -> Anwendung registrieren, \
                         Typ „Öffentlich“, OAuth-Redirect http://localhost, Kategorie „Broadcaster Suite“. Die Client-ID \
                         in Novas Einstellungen unter „Stream & OBS“ eintragen.",
                    ));
                }
                (
                    "https://id.twitch.tv/oauth2/device",
                    "https://id.twitch.tv/oauth2/token",
                    vec![("client_id", c.twitch_client_id.clone()), ("scopes", "channel:manage:broadcast user:write:chat".into())],
                    None,
                )
            }
            "youtube" => {
                if c.youtube_client_id.is_empty() || c.youtube_client_secret.is_empty() {
                    return Err(ToolError::new(
                        "Für YouTube fehlen Client-ID und Secret. Einmalig: console.cloud.google.com -> Projekt anlegen -> \
                         „YouTube Data API v3“ aktivieren -> OAuth-Zustimmung (extern, dich als Testnutzer) -> Anmeldedaten -> \
                         OAuth-Client-ID, Typ „Fernseher und Geräte mit begrenzter Eingabe“. ID und Secret in Novas \
                         Einstellungen unter „Stream & OBS“ eintragen.",
                    ));
                }
                (
                    "https://oauth2.googleapis.com/device/code",
                    "https://oauth2.googleapis.com/token",
                    vec![("client_id", c.youtube_client_id.clone()), ("scope", "https://www.googleapis.com/auth/youtube".into())],
                    Some(c.youtube_client_secret.clone()),
                )
            }
            _ => return Err(ToolError::new("plattform muss twitch oder youtube sein")),
        };
        let r: Value = self
            .client
            .post(code_url)
            .form(&form)
            .send()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?
            .json()
            .await
            .map_err(|e| ToolError::new(e.to_string()))?;
        let device = r["device_code"].as_str().ok_or_else(|| ToolError::new(format!("Anmeldung nicht möglich: {}", cut(&r.to_string(), 300))))?.to_string();
        let user_code = r["user_code"].as_str().unwrap_or_default().to_string();
        let url = r["verification_uri"].as_str().or(r["verification_url"].as_str()).unwrap_or_default().to_string();
        let interval = r["interval"].as_u64().unwrap_or(5).max(2);
        let expires = r["expires_in"].as_u64().unwrap_or(600).min(1800);
        let _ = self.fenster.starten(&url, &[]);

        // Im Hintergrund warten, bis er im Browser bestätigt hat
        let client = self.client.clone();
        let settings = self.settings.clone();
        let path = self.settings_path.clone();
        let platform = platform.to_string();
        let mut poll: Vec<(&'static str, String)> = vec![
            ("device_code", device),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code".into()),
        ];
        poll.extend(form.into_iter().filter(|(k, _)| *k != "scope"));
        if let Some(s) = secret {
            poll.push(("client_secret", s));
        }
        let token_url = token_url.to_string();
        tokio::spawn(async move {
            let mut wait = interval;
            let mut left = expires;
            while left > 0 {
                tokio::time::sleep(Duration::from_secs(wait)).await;
                left = left.saturating_sub(wait);
                let Ok(resp) = client.post(&token_url).form(&poll).send().await else { continue };
                let v: Value = resp.json().await.unwrap_or(Value::Null);
                if let Some(tok) = v["access_token"].as_str() {
                    let snapshot = {
                        let mut s = settings.write().unwrap_or_else(|e| e.into_inner());
                        let refresh = v["refresh_token"].as_str().unwrap_or_default().to_string();
                        if platform == "twitch" {
                            s.obs.twitch_token = tok.to_string();
                            s.obs.twitch_refresh = refresh;
                        } else {
                            s.obs.youtube_refresh = refresh;
                        }
                        s.clone()
                    };
                    let _ = snapshot.save(&path);
                    log::info!("{platform} verbunden");
                    return;
                }
                let err = format!("{} {}", v["error"].as_str().unwrap_or_default(), v["message"].as_str().unwrap_or_default());
                if err.contains("slow_down") {
                    wait += 5;
                } else if !err.contains("pending") {
                    log::warn!("{platform}-Anmeldung abgebrochen: {err}");
                    return;
                }
            }
        });
        Ok(format!(
            "Browser geöffnet: {url}\nCode: {user_code}\nSag ihm den Code (zeig ihn auch mit anzeigen) und dass er im Browser bestätigen soll. \
             Nova merkt die Anmeldung danach von selbst; prüfen mit stream_info_setzen."
        ))
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[async_trait::async_trait]
impl Plugin for ObsPlugin {
    fn name(&self) -> &str {
        "obs"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "obs_starten",
                "Startet OBS (oder nimmt das offene), legt es an seinen Platz (Bildschirm 2, links unten) und verbindet \
                 sich ohne Maus. Bei „starte OBS“, „mach den Stream fertig“ usw. Vorher kurz „Moment, ich starte OBS“ sagen.",
                json!({}),
                &[],
            ),
            tool(
                "obs_modus",
                "Nach seiner Antwort auf „Stream oder Aufnahme?“: stream = Starting-Szene, aufnahme = Aufnahme-Szene, \
                 dazu ein Bereitschafts-Check. Startet nichts.",
                json!({"modus": {"type": "string", "enum": ["stream", "aufnahme"]}}),
                &["modus"],
            ),
            tool(
                "obs_szene",
                "Wechselt in OBS die Szene (ungefährer Name reicht, z. B. „starting“, „game“, „pause“).",
                json!({"name": {"type": "string"}}),
                &["name"],
            ),
            tool(
                "obs_pruefen",
                "Prüft OBS: aktive Szene, ausgeblendete Quellen, stumme Mikros, Speicherplatz, Leistung, ob Stream/Aufnahme läuft.",
                json!({}),
                &[],
            ),
            tool(
                "obs_steuern",
                "Startet/beendet Stream oder Aufnahme. Nur auf seinen ausdrücklichen Befehl („geh live“, „starte die Aufnahme“).",
                json!({"aktion": {"type": "string", "enum": ["stream_starten", "stream_beenden", "aufnahme_starten", "aufnahme_beenden", "aufnahme_pausieren", "aufnahme_fortsetzen"]}}),
                &["aktion"],
            ),
            tool(
                "vtuber_starten",
                "Startet VTube Studio über Steam und prüft, ob die Kamera sein Gesicht erkennt (sonst sagt das Ergebnis, \
                 wie du die Kamera einschaltest).",
                json!({}),
                &[],
            ),
            tool(
                "stream_info_setzen",
                "Setzt Titel (und Beschreibung, Kategorie, Tags) auf Twitch/YouTube. Text vorher selbst schreiben, im Stil aus \
                 dem Kontext, mit ausgefallenen Emojis/Kaomojis: passende holst du mit webseite_lesen von \
                 https://emojidb.org/<englisches-stichwort>-emojis (z. B. horror-emojis). Titel kurz vorlesen, dann setzen.",
                json!({
                    "titel": {"type": "string"},
                    "beschreibung": {"type": "string"},
                    "spiel": {"type": "string", "description": "Twitch-Kategorie, z. B. Minecraft"},
                    "tags": {"type": "array", "items": {"type": "string"}}
                }),
                &["titel"],
            ),
            tool(
                "stream_konto_verbinden",
                "Einmalig Twitch oder YouTube mit Nova verbinden (Code im Browser bestätigen).",
                json!({"plattform": {"type": "string", "enum": ["twitch", "youtube"]}}),
                &["plattform"],
            ),
            tool(
                "stream_chat_schreiben",
                "Schreibt in seinem Namen in den Stream-Chat (Twitch und/oder YouTube) – über die Schnittstelle, ohne Maus \
                 und ohne sein Spiel zu stören. Z. B. „schreib den Discord-Link in den Chat“. Nur auf seinen Wunsch. \
                 Auch für seinen Citrus Bot (CitrusTools, Pro): der reagiert auf Chat-Befehle von ihm (Giveaways, Umfragen, \
                 Timer, eigene Befehle) – Befehl einfach als text schicken. Welche Befehle es gibt, steht in seinem \
                 CitrusTools-Dashboard; frag ihn und merk sie dir.",
                json!({
                    "text": {"type": "string"},
                    "plattform": {"type": "string", "enum": ["twitch", "youtube", "beide"], "description": "Standard: wo er streamt"}
                }),
                &["text"],
            ),
            tool(
                "hype_spiele",
                "Was auf Twitch gerade am meisten geschaut wird (Top-Spiele mit Zuschauerzahlen). Für „was ist gerade im Hype?“; \
                 für News dazu internet_suchen.",
                json!({}),
                &[],
            ),
        ]
    }

    fn handle(&self, _tool: &str, _args: &Value) -> Result<String, ToolError> {
        Err(ToolError::new("nur asynchron"))
    }

    async fn handle_async(&self, name: &str, args: &Value) -> Result<String, ToolError> {
        match name {
            "obs_starten" => self.start_obs().await,
            "obs_modus" => {
                let c = self.cfg();
                let mut obs = self.obs().await?;
                let stream = arg_str(args, "modus") != Some("aufnahme");
                let scene = self.switch(&mut obs, if stream { &c.szene_start } else { &c.szene_aufnahme }).await?;
                let check = self.check(&mut obs).await?;
                let next = if stream {
                    "Jetzt fragen: „Mit oder ohne VTuber?“ (mit = vtuber_starten). Danach: „Was streamst du heute?“ und \
                     Titel/Beschreibung mit stream_info_setzen. Live gehen erst auf seinen Befehl."
                } else {
                    "Sag kurz, ob alles passt (Warnungen nennen). Aufnahme starten erst auf seinen Befehl."
                };
                Ok(format!("Szene „{scene}“ aktiv.\n{check}\n{next}"))
            }
            "obs_szene" => {
                let mut obs = self.obs().await?;
                let wanted = arg_str(args, "name").ok_or_else(|| ToolError::new("name fehlt"))?;
                Ok(format!("Szene „{}“ aktiv.", self.switch(&mut obs, wanted).await?))
            }
            "obs_pruefen" => {
                let mut obs = self.obs().await?;
                self.check(&mut obs).await
            }
            "obs_steuern" => {
                let (req, done) = match arg_str(args, "aktion").unwrap_or_default() {
                    "stream_starten" => ("StartStream", "Stream läuft."),
                    "stream_beenden" => ("StopStream", "Stream beendet."),
                    "aufnahme_starten" => ("StartRecord", "Aufnahme läuft."),
                    "aufnahme_beenden" => ("StopRecord", "Aufnahme beendet."),
                    "aufnahme_pausieren" => ("PauseRecord", "Aufnahme pausiert."),
                    "aufnahme_fortsetzen" => ("ResumeRecord", "Aufnahme läuft weiter."),
                    a => return Err(ToolError::new(format!("Unbekannte Aktion: {a}"))),
                };
                let mut obs = self.obs().await?;
                let r = obs.call(req, Value::Null).await.map_err(ToolError::new)?;
                Ok(match r["outputPath"].as_str() {
                    Some(p) => format!("{done} Datei: {p}"),
                    None => done.into(),
                })
            }
            "vtuber_starten" => self.vtuber().await,
            "stream_info_setzen" => {
                let title = arg_str(args, "titel").ok_or_else(|| ToolError::new("titel fehlt"))?;
                let desc = arg_str(args, "beschreibung");
                let game = arg_str(args, "spiel");
                let tags: Vec<String> =
                    args["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect();
                let c = self.cfg();
                let p = c.plattform.to_lowercase();
                let mut out = vec![];
                let mut errors = vec![];
                if p.contains("twitch") || p == "beide" {
                    match self.twitch_set(title, game, &tags).await {
                        Ok(m) => out.push(m),
                        Err(e) => errors.push(e.0),
                    }
                }
                if p.contains("youtube") || p == "beide" {
                    match self.youtube_set(title, desc).await {
                        Ok(m) => out.push(m),
                        Err(e) => errors.push(e.0),
                    }
                }
                if out.is_empty() {
                    return Err(ToolError::new(format!(
                        "{} Notlösung: Titel und Beschreibung mit anzeigen zeigen, damit er sie kopieren kann.",
                        errors.join(" ")
                    )));
                }
                let t = title.to_string();
                self.save(move |o| {
                    o.letzte_titel.retain(|x| x != &t);
                    o.letzte_titel.insert(0, t);
                    o.letzte_titel.truncate(5);
                });
                out.extend(errors);
                Ok(out.join(" "))
            }
            "stream_konto_verbinden" => self.connect_account(arg_str(args, "plattform").unwrap_or_default()).await,
            "stream_chat_schreiben" => {
                let text = arg_str(args, "text").ok_or_else(|| ToolError::new("text fehlt"))?;
                let p = arg_str(args, "plattform").map(str::to_lowercase).unwrap_or_else(|| self.cfg().plattform.to_lowercase());
                let (mut ok, mut errors) = (vec![], vec![]);
                if p.contains("twitch") || p == "beide" {
                    match self.twitch_chat(text).await {
                        Ok(m) => ok.push(m),
                        Err(e) => errors.push(e.0),
                    }
                }
                if p.contains("youtube") || p == "beide" {
                    match self.youtube_chat(text).await {
                        Ok(m) => ok.push(m),
                        Err(e) => errors.push(e.0),
                    }
                }
                if ok.is_empty() {
                    return Err(ToolError::new(errors.join(" ")));
                }
                ok.extend(errors);
                Ok(ok.join(" "))
            }
            "hype_spiele" => {
                if self.cfg().twitch_refresh.is_empty() {
                    return Err(ToolError::new(
                        "Twitch ist nicht verbunden. Nimm internet_suchen (z. B. „meistgeschaute Spiele Twitch heute“, \
                         „Steam Topseller“, „Gaming News heute“).",
                    ));
                }
                let r = self.twitch(reqwest::Method::GET, "games/top?first=10", None).await?;
                let mut out = vec!["Top-Spiele auf Twitch gerade:".to_string()];
                for (i, g) in r["data"].as_array().into_iter().flatten().enumerate() {
                    out.push(format!("{}. {}", i + 1, g["name"].as_str().unwrap_or("?")));
                }
                out.push("Für Hintergründe internet_suchen; anbieten, es mit anzeigen oder im Browser zu zeigen.".into());
                Ok(out.join("\n"))
            }
            _ => Err(ToolError::new(format!("Unbekannt: {name}"))),
        }
    }

    fn context(&self) -> String {
        let c = self.cfg();
        let mut s = format!("Stream-Stil für Titel/Beschreibung: {}", c.stil);
        if !c.letzte_titel.is_empty() {
            s.push_str(&format!(" Letzte Titel: {}", c.letzte_titel.join(" | ")));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::net::TcpListener;

    #[test]
    fn auth_matches_obs_formula() {
        // Gleiche Rechnung wie in der obs-websocket-Doku, Schritt für Schritt
        let secret = B64.encode(Sha256::digest(b"supersecretpasswordsalt"));
        let expect = B64.encode(Sha256::digest(format!("{secret}challenge").as_bytes()));
        assert_eq!(obs_auth("supersecretpassword", "salt", "challenge"), expect);
        assert_eq!(expect.len(), 44);
    }

    #[test]
    fn scenes_are_found_loosely() {
        let s: Vec<String> = ["Starting Soon", "Ingame", "Szene Aufnahme", "BRB"].iter().map(|x| x.to_string()).collect();
        assert_eq!(find_scene(&s, "Starting").as_deref(), Some("Starting Soon"));
        assert_eq!(find_scene(&s, "start overlay").as_deref(), Some("Starting Soon"));
        assert_eq!(find_scene(&s, "aufnahme").as_deref(), Some("Szene Aufnahme"));
        assert_eq!(find_scene(&s, "recording").as_deref(), Some("Szene Aufnahme"));
        assert_eq!(find_scene(&s, "pause").as_deref(), Some("BRB"));
        assert_eq!(find_scene(&s, "game").as_deref(), Some("Ingame"));
        assert_eq!(find_scene(&s, "xyz"), None);
    }

    #[derive(Default)]
    struct FakeFenster {
        log: Mutex<Vec<String>>,
    }
    impl Fenster for FakeFenster {
        fn starten(&self, ziel: &str, _: &[&str]) -> Result<(), String> {
            self.log.lock().unwrap().push(format!("start {ziel}"));
            Ok(())
        }
        fn laeuft(&self, _: &str) -> bool {
            true
        }
        fn platzieren(&self, p: &str, n: usize, b: &str) -> Result<String, String> {
            self.log.lock().unwrap().push(format!("platz {p} {n} {b}"));
            Ok("platziert".into())
        }
    }

    /// Ein kleines Schein-OBS mit Passwort „pw“.
    async fn fake_obs() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                    let hello = json!({"op": 0, "d": {"rpcVersion": 1, "authentication": {"salt": "s", "challenge": "c"}}});
                    ws.send(Message::Text(hello.to_string())).await.unwrap();
                    let mut scene = "Ingame".to_string();
                    while let Some(Ok(Message::Text(t))) = ws.next().await {
                        let m: Value = serde_json::from_str(&t).unwrap();
                        if m["op"] == 1 {
                            if m["d"]["authentication"] != obs_auth("pw", "s", "c") {
                                let _ = ws
                                    .send(Message::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
                                        code: 4009.into(),
                                        reason: "auth".into(),
                                    })))
                                    .await;
                                return;
                            }
                            ws.send(Message::Text(json!({"op": 2, "d": {"negotiatedRpcVersion": 1}}).to_string())).await.unwrap();
                            continue;
                        }
                        let d = &m["d"];
                        let data = match d["requestType"].as_str().unwrap() {
                            "GetSceneList" => json!({"currentProgramSceneName": scene, "scenes": [
                                {"sceneName": "Aufnahme"}, {"sceneName": "Ingame"}, {"sceneName": "Starting Soon"}]}),
                            "SetCurrentProgramScene" => {
                                scene = d["requestData"]["sceneName"].as_str().unwrap().to_string();
                                json!({})
                            }
                            "GetSceneItemList" => json!({"sceneItems": [
                                {"sourceName": "Cam", "sceneItemEnabled": true}, {"sourceName": "Alt", "sceneItemEnabled": false}]}),
                            "GetInputList" => json!({"inputs": [{"inputName": "Mikro", "inputKind": "wasapi_input_capture"}]}),
                            "GetInputMute" => json!({"inputMuted": true}),
                            "StartRecord" => json!({}),
                            _ => {
                                let r = json!({"op": 7, "d": {"requestId": d["requestId"], "requestStatus": {"result": false, "code": 204, "comment": "nein"}}});
                                ws.send(Message::Text(r.to_string())).await.unwrap();
                                continue;
                            }
                        };
                        let r = json!({"op": 7, "d": {"requestType": d["requestType"], "requestId": d["requestId"],
                            "requestStatus": {"result": true, "code": 100}, "responseData": data}});
                        ws.send(Message::Text(r.to_string())).await.unwrap();
                    }
                });
            }
        });
        format!("ws://{addr}")
    }

    fn plugin(url: String, pw: &str) -> (ObsPlugin, Arc<FakeFenster>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.obs.url = url;
        s.obs.passwort = pw.into();
        let f = Arc::new(FakeFenster::default());
        (ObsPlugin::new(Arc::new(RwLock::new(s)), dir.path().join("s.json"), f.clone()), f, dir)
    }

    #[tokio::test]
    async fn obs_flow_over_websocket() {
        let url = fake_obs().await;
        let (p, f, _d) = plugin(url.clone(), "pw");
        let out = p.handle_async("obs_starten", &json!({})).await.unwrap();
        assert!(out.contains("Starting Soon, Ingame, Aufnahme"), "{out}");
        assert!(f.log.lock().unwrap().contains(&"platz obs64 2 links-unten".to_string()));

        let out = p.handle_async("obs_modus", &json!({"modus": "stream"})).await.unwrap();
        assert!(out.contains("„Starting Soon“ aktiv"), "{out}");
        assert!(out.contains("Mikro ist stumm") && out.contains("ausgeblendet: Alt"), "{out}");
        assert!(out.contains("VTuber"));

        let out = p.handle_async("obs_modus", &json!({"modus": "aufnahme"})).await.unwrap();
        assert!(out.contains("„Aufnahme“ aktiv"), "{out}");
        assert_eq!(p.handle_async("obs_steuern", &json!({"aktion": "aufnahme_starten"})).await.unwrap(), "Aufnahme läuft.");
        assert!(p.handle_async("obs_steuern", &json!({"aktion": "stream_starten"})).await.unwrap_err().0.contains("nein"));
        assert!(p.handle_async("obs_szene", &json!({"name": "pause"})).await.unwrap_err().0.contains("Keine Szene"));

        let (bad, _, _d2) = plugin(url, "falsch");
        assert!(bad.handle_async("obs_pruefen", &json!({})).await.unwrap_err().0.contains("Passwort"));
    }

    #[tokio::test]
    async fn obs_missing_is_explained() {
        let (p, _, _d) = plugin("ws://127.0.0.1:1".into(), "");
        assert!(p.handle_async("obs_pruefen", &json!({})).await.unwrap_err().0.contains("WebSocket-Server aktivieren"));
    }

    #[tokio::test]
    async fn stream_info_without_accounts_falls_back() {
        let (p, _, _d) = plugin("ws://127.0.0.1:1".into(), "");
        let e = p.handle_async("stream_info_setzen", &json!({"titel": "Test"})).await.unwrap_err().0;
        assert!(e.contains("Twitch ist nicht verbunden") && e.contains("YouTube ist nicht verbunden") && e.contains("anzeigen"), "{e}");
        assert!(p.handle_async("stream_konto_verbinden", &json!({"plattform": "twitch"})).await.unwrap_err().0.contains("Client-ID"));
        let e = p.handle_async("stream_chat_schreiben", &json!({"text": "discord.gg/x"})).await.unwrap_err().0;
        assert!(e.contains("Twitch ist nicht verbunden") && e.contains("YouTube ist nicht verbunden"), "{e}");
    }
}
