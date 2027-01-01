//! Fernverbindung zwischen Handy und PC über einen öffentlichen Nachrichten-Briefkasten (ntfy.sh).
//!
//! Das Heimnetz allein reicht oft nicht: Firewall, Gäste-WLAN, Mesh-Router oder das Handy ist gar nicht zu Hause.
//! Deshalb hören PC und Handy zusätzlich auf je einen geheimen „Briefkasten“ bei ntfy.sh. Name und Schlüssel
//! leiten sich aus dem Kopplungs-Schlüssel ab, den nur die beiden kennen; alles ist mit AES-256-GCM verschlüsselt.
//! ntfy.sh sieht nur Datenmüll.
//!
//! Das Handy schickt Anfragen (dieselben wie im Heimnetz, z. B. /status oder /werkzeug) in den PC-Briefkasten,
//! der PC antwortet in den Handy-Briefkasten. Ändert sich Novas Wohnort, meldet der PC das von sich aus.

use crate::link::{Link, LinkHost};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_URL: &str = "https://ntfy.sh";
/// Die Leitung zur Brillen-Web-App läuft über ein „Rohr“ (Piping Server), nicht über ntfy.sh:
/// ntfy.sh lehnt seit dem 16.12.2026 jedes Absenden von fremden Webseiten ab, und die Brillen-App ist eine Webseite.
/// Ein Rohr verbindet ein POST und ein GET auf demselben Pfad direkt miteinander und speichert nichts.
/// Genauso in `brille-web/leitung.js`.
pub const BRILLE_ROHR_URL: &str = "https://ppng.io";
/// So lange wartet eine Antwort darauf, dass die Brillen-App sie abholt.
const BRILLE_WARTE: Duration = Duration::from_secs(6);
/// Discord auf der Brille: so oft sieht Nova nach Neuem, solange die Brillen-App offen ist.
const DISCORD_TAKT: Duration = Duration::from_secs(15);
/// Höchstens so oft sagt Nova Neues von Discord an (was dazwischen kommt, wird gesammelt).
const DISCORD_PAUSE_MS: i64 = 90_000;
/// So lange gilt nach „Soll ich Discord öffnen?“ ein „Ja“ als Antwort darauf
/// (großzügig: Die Brille sagt die Frage erst an, wenn Nova gerade nichts anderes spricht).
const DISCORD_FRAGE_MS: i64 = 45_000;
/// Ohne Lebenszeichen der Brillen-App nach dieser Zeit gilt sie als zu (sie klopft alle 40 s an).
const BRILLE_OFFEN_MS: i64 = 120_000;
/// Ältere Anfragen werden ignoriert (gegen Wiederholung abgefangener Nachrichten).
const MAX_AGE_SECS: i64 = 120;

pub struct Keys {
    pub pc_topic: String,
    pub handy_topic: String,
    pub key: [u8; 32],
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Briefkasten-Namen und Schlüssel aus dem Kopplungs-Schlüssel (genauso in der App, `Relay.kt`).
pub fn keys(token: &str) -> Keys {
    let h = |p: &str| Sha256::digest(format!("{p}{token}").as_bytes());
    Keys {
        pc_topic: format!("nova{}", &hex(&h("nova-pc:"))[..24]),
        handy_topic: format!("nova{}", &hex(&h("nova-handy:"))[..24]),
        key: h("nova-key:").into(),
    }
}

/// Pfade und Schlüssel der Brillen-Web-App (genauso in `brille-web/krypto.js`).
/// `pc_topic` = Fragen von der Brille, `handy_topic` + Name der App („von“) = Antworten an diese App.
pub fn brille_keys(token: &str) -> Keys {
    let h = |p: &str| Sha256::digest(format!("{p}{token}").as_bytes());
    Keys {
        pc_topic: format!("novab{}", &hex(&h("nova-brille-pc:"))[..24]),
        handy_topic: format!("novab{}", &hex(&h("nova-brille-antwort:"))[..24]),
        key: h("nova-brille-key:").into(),
    }
}

/// So lange nach Novas „Ja?“ gilt der nächste Satz von der Brille ohne Anrede.
const BRILLE_WACH_MS: i64 = 14_000;
/// Längere Antworten passen nicht ins Brillen-Display.
const BRILLE_MAX_ANTWORT: usize = 1500;

pub fn seal(key: &[u8; 32], plain: &[u8]) -> String {
    let cipher = Aes256Gcm::new_from_slice(key).expect("Schlüssellänge");
    let mut nonce = [0u8; 12];
    getrandom::getrandom(&mut nonce).expect("Zufall");
    let ct = cipher.encrypt(Nonce::from_slice(&nonce), plain).expect("verschlüsseln");
    let mut out = nonce.to_vec();
    out.extend(ct);
    base64::engine::general_purpose::STANDARD.encode(out)
}

pub fn open(key: &[u8; 32], sealed: &str) -> Option<Vec<u8>> {
    let raw = base64::engine::general_purpose::STANDARD.decode(sealed.trim()).ok()?;
    if raw.len() < 13 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(Nonce::from_slice(&raw[..12]), &raw[12..]).ok()
}

pub struct Relay {
    pub base: String,
    client: reqwest::Client,
    link: Arc<Link>,
    /// Verbindung zum Briefkasten steht
    pub connected: AtomicBool,
    seen: Mutex<VecDeque<(String, i64)>>,
    /// Adresse des Rohr-Dienstes für die Brille
    pub brille_base: String,
    brille_client: reqwest::Client,
    /// Je offener Brillen-App eine Schlange: Auf einem Pfad darf nur einer gleichzeitig senden
    brille_reihen: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Umzüge: Nach einem Abriss holt eine App unter neuem Namen ab (alt → neu)
    brille_umzuege: Mutex<VecDeque<(String, String)>>,
    /// Die App, die sich zuletzt gemeldet hat
    brille_kunde: Mutex<String>,
    /// Novas letzte Antwort an die Brille (für „redet er noch mit mir?“ direkt danach)
    brille_letzte: Mutex<String>,
    /// Gehörte Sätze der Brille der Reihe nach verstehen („Hey Nova“ vor der Bitte, die gleich danach kommt)
    brille_reihe: tokio::sync::Mutex<()>,
    /// Bis wann (ms) der nächste Satz ohne Anrede gilt, weil Nova gerade mit „Ja?“ aufgehorcht hat
    brille_wach_bis: std::sync::atomic::AtomicI64,
    /// Wann (ms) die Brillen-App zuletzt etwas geschickt hat
    brille_zuletzt: std::sync::atomic::AtomicI64,
    /// Bis wann (ms) Novas Frage „Soll ich Discord öffnen?“ offen ist
    brille_discord_frage_bis: std::sync::atomic::AtomicI64,
    /// Zugang zu Discord (Novas Bot) für die Brille
    discord: std::sync::RwLock<Arc<dyn crate::tools::discord::DiscordApi>>,
}

/// Was die Discord-Wache der Brille sich zwischen zwei Runden merkt.
#[derive(Default)]
pub struct DiscordStand {
    wacht: crate::brille_discord::Wacht,
    aktiv: bool,
    wartend: Vec<crate::brille_discord::Neu>,
    letzte_ansage: i64,
}

impl Relay {
    pub fn new(base: &str, link: Arc<Link>) -> Arc<Self> {
        let rohr = std::env::var("NOVA_BRILLE_ROHR").unwrap_or_else(|_| BRILLE_ROHR_URL.to_string());
        Self::mit_rohr(base, &rohr, link)
    }

    /// Wie `new`, mit eigener Adresse für den Rohr-Dienst der Brille (Tests).
    pub fn mit_rohr(base: &str, rohr: &str, link: Arc<Link>) -> Arc<Self> {
        // Die Anfrage an das Rohr wartet oft minutenlang auf Post: Lebenszeichen auf der Verbindung merken,
        // wenn sie unterwegs gestorben ist (PC war im Ruhezustand, Router neu gestartet).
        let mut brille = reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).tcp_keepalive(Duration::from_secs(20));
        // Nur für Tests hinter einem Prüf-Proxy: zusätzliche Stamm-Zertifikate
        if let Ok(datei) = std::env::var("NOVA_EXTRA_CA") {
            if let Ok(pem) = std::fs::read(datei) {
                for z in reqwest::Certificate::from_pem_bundle(&pem).unwrap_or_default() {
                    brille = brille.add_root_certificate(z);
                }
            }
        }
        Arc::new(Self {
            base: base.trim_end_matches('/').to_string(),
            client: reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build().expect("HTTP-Client"),
            link,
            connected: AtomicBool::new(false),
            seen: Mutex::new(VecDeque::new()),
            brille_base: rohr.trim_end_matches('/').to_string(),
            brille_client: brille.build().expect("HTTP-Client"),
            brille_reihen: Mutex::new(HashMap::new()),
            brille_umzuege: Mutex::new(VecDeque::new()),
            brille_kunde: Mutex::new(String::new()),
            brille_letzte: Mutex::new(String::new()),
            brille_reihe: tokio::sync::Mutex::new(()),
            brille_wach_bis: std::sync::atomic::AtomicI64::new(0),
            brille_zuletzt: std::sync::atomic::AtomicI64::new(0),
            brille_discord_frage_bis: std::sync::atomic::AtomicI64::new(0),
            discord: std::sync::RwLock::new(Arc::new(crate::tools::discord::HttpDiscord::default())),
        })
    }

    /// Ein anderes Discord einsetzen (Tests).
    pub fn set_discord(&self, api: Arc<dyn crate::tools::discord::DiscordApi>) {
        *self.discord.write().unwrap_or_else(|e| e.into_inner()) = api;
    }

    fn discord_api(&self) -> Arc<dyn crate::tools::discord::DiscordApi> {
        self.discord.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Token von Novas Discord-Bot (leer = Discord nicht verbunden)
    fn discord_token(&self) -> String {
        self.link.settings.read().map(|s| s.discord_bot_token.trim().to_string()).unwrap_or_default()
    }

    /// Ansagen von Discord auf der Brille abgeschaltet? (Einstellung „brille_discord“ = „aus“)
    fn discord_stumm(&self) -> bool {
        self.link.settings.read().map(|s| s.extra_text("brille_discord") == "aus").unwrap_or(false)
    }

    /// Der schnelle Weg: Die Brille spricht selbst mit Google (Gemini Live) und braucht den PC nur noch für das,
    /// was am PC passiert. Dafür bekommt sie (verschlüsselt über die Leitung) den Google-Schlüssel, den Namen, die
    /// Stimme und das, was Nova über ihn weiß. `None` = aus: kein Schlüssel eingetragen, in den Einstellungen
    /// abgeschaltet („brille_direkt“ = „aus“) oder die Sicherheitssperre gilt.
    fn direkt_paket(&self) -> Option<Value> {
        if crate::wache::wache().is_lockdown() {
            return None;
        }
        let (key, name, stimme) = {
            let s = self.link.settings.read().ok()?;
            if s.extra_text("brille_direkt") == "aus" {
                return None;
            }
            (s.frei_google_key.trim().to_string(), s.user_name.clone(), s.google_stimme.clone())
        };
        if key.is_empty() {
            return None;
        }
        // Die neuesten 60 Dinge, die Nova über ihn weiß (kurz gehalten: Das steht bei jeder Verbindung in der Anweisung)
        let mut fakten: Vec<String> = self
            .link
            .memory
            .facts()
            .unwrap_or_default()
            .into_iter()
            .map(|f| format!("[{}] {}", f.category, f.content.chars().take(200).collect::<String>()))
            .collect();
        if fakten.len() > 60 {
            fakten.drain(..fakten.len() - 60);
        }
        Some(json!({"key": key, "name": name, "stimme": stimme, "fakten": fakten}))
    }

    /// Die Discord-Ansicht für die Brille, oder in Worten, warum es nicht geht.
    async fn discord_ansicht(&self, id: &str) -> Value {
        let token = self.discord_token();
        if token.is_empty() {
            return json!({"typ": "fehler", "id": id, "fehler": "Discord ist am PC noch nicht verbunden. In Nova am PC unter Einstellungen, Discord den Bot-Token eintragen."});
        }
        match crate::brille_discord::ansicht(self.discord_api().as_ref(), &token).await {
            Ok(mut v) => {
                v["typ"] = json!("discord");
                v["id"] = json!(id);
                v
            }
            Err(e) => json!({"typ": "fehler", "id": id, "fehler": e.0}),
        }
    }

    /// Eine Runde der Discord-Wache für die Brille: Neues suchen und ansagen. → Pause bis zur nächsten Runde.
    /// Nachgesehen wird nur, solange die Brillen-App offen ist.
    pub async fn discord_runde(self: &Arc<Self>, st: &mut DiscordStand) -> Duration {
        use std::sync::atomic::Ordering::SeqCst;
        let jetzt = chrono::Utc::now().timestamp_millis();
        let offen = jetzt - self.brille_zuletzt.load(SeqCst) < BRILLE_OFFEN_MS;
        let (brille, token) = if offen { (self.brille_token(), self.discord_token()) } else { (String::new(), String::new()) };
        if !offen || brille.is_empty() || token.is_empty() || self.discord_stumm() {
            if st.aktiv {
                st.wacht.vergessen();
                st.wartend.clear();
                st.aktiv = false;
            }
            return Duration::from_secs(3);
        }
        st.aktiv = true;
        match st.wacht.neues(self.discord_api().as_ref(), &token).await {
            Ok(neu) => st.wartend.extend(neu),
            Err(e) => {
                log::warn!("Discord für die Brille: {}", e.0);
                return Duration::from_secs(60);
            }
        }
        // Viel los: nicht endlos sammeln
        if st.wartend.len() > 50 {
            let ab = st.wartend.len() - 50;
            st.wartend.drain(..ab);
        }
        if st.wartend.is_empty() || jetzt - st.letzte_ansage < DISCORD_PAUSE_MS {
            return DISCORD_TAKT;
        }
        let kunde = self.brille_kunde.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if kunde.is_empty() {
            return DISCORD_TAKT;
        }
        let (sag, kurz) = crate::brille_discord::ansage(&st.wartend);
        let mut meldung = json!({"typ": "meldung", "id": format!("m{jetzt}"), "quelle": "discord", "text": sag, "kurz": kurz});
        // Alles vom selben Server: dessen Namen fürs Display mitgeben
        if st.wartend.iter().all(|n| n.server == st.wartend[0].server) {
            meldung["server"] = json!(st.wartend[0].server);
        }
        if let Some((ton, art)) = self.link.brille_ton(&sag).await {
            meldung["ton"] = json!(ton);
            meldung["ton_art"] = json!(art);
        }
        match self.send_to_glasses(&brille, &kunde, &meldung).await {
            Ok(()) => {
                st.wartend.clear();
                st.letzte_ansage = jetzt;
                self.brille_discord_frage_bis.store(chrono::Utc::now().timestamp_millis() + DISCORD_FRAGE_MS, SeqCst);
            }
            // Die Brille holt gerade nicht ab: beim nächsten Mal nochmal versuchen
            Err(e) => log::warn!("Discord-Meldung an die Brille: {e}"),
        }
        DISCORD_TAKT
    }

    /// Ist das die Antwort auf „Soll ich Discord öffnen?“ oder die Bitte, Discord zu zeigen?
    /// → die fertige Antwort an die Brille, sonst None (dann geht der Satz den normalen Weg).
    async fn discord_bitte(&self, id: &str, text: &str, beginn: i64) -> Option<Value> {
        use std::sync::atomic::Ordering::SeqCst;
        if beginn < self.brille_discord_frage_bis.load(SeqCst) {
            match crate::brille_discord::ja_nein(text) {
                Some(true) => {
                    self.brille_discord_frage_bis.store(0, SeqCst);
                    return Some(self.discord_ansicht(id).await);
                }
                Some(false) => {
                    self.brille_discord_frage_bis.store(0, SeqCst);
                    return Some(json!({"typ": "antwort", "id": id, "antwort": "Okay."}));
                }
                None => {}
            }
        }
        if crate::brille_discord::will_discord(text) {
            self.brille_discord_frage_bis.store(0, SeqCst);
            return Some(self.discord_ansicht(id).await);
        }
        None
    }

    fn token(&self) -> String {
        self.link.settings.read().map(|s| s.handy_token.clone()).unwrap_or_default()
    }

    /// Schickt etwas verschlüsselt in den Handy-Briefkasten.
    pub async fn send_to_phone(&self, value: &Value) -> Result<(), String> {
        let token = self.token();
        if token.is_empty() {
            return Err("nicht gekoppelt".into());
        }
        let k = keys(&token);
        let body = seal(&k.key, value.to_string().as_bytes());
        let resp = self
            .client
            .post(format!("{}/{}", self.base, k.handy_topic))
            .timeout(Duration::from_secs(20))
            .body(body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("Briefkasten: {}", resp.status()));
        }
        Ok(())
    }

    /// Ereignis ans Handy (Wohnort geändert, Erinnerung …). Läuft im Hintergrund.
    pub fn push_event(self: &Arc<Self>, mut event: Value) {
        event["typ"] = json!("ereignis");
        let me = self.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Err(e) = me.send_to_phone(&event).await {
                    log::warn!("Fernverbindung: {e}");
                }
            });
        }
    }

    fn first_time(&self, id: &str) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.iter().any(|(s, _)| s == id) {
            return false;
        }
        seen.push_back((id.to_string(), chrono::Utc::now().timestamp()));
        if seen.len() > 200 {
            seen.pop_front();
        }
        true
    }

    /// Vor wie vielen Sekunden diese Anfrage zum ersten Mal kam.
    fn seen_age(&self, id: &str) -> Option<i64> {
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.iter().find(|(s, _)| s == id).map(|(_, t)| chrono::Utc::now().timestamp() - t)
    }

    async fn message_text(&self, msg: &Value) -> Option<String> {
        if let Some(url) = msg["attachment"]["url"].as_str() {
            // Große Nachrichten legt ntfy als Anhang ab – nur vom eigenen Briefkasten-Server laden
            if !url.starts_with(&self.base) {
                return None;
            }
            return self.client.get(url).timeout(Duration::from_secs(20)).send().await.ok()?.text().await.ok();
        }
        msg["message"].as_str().map(String::from)
    }

    async fn on_request(self: &Arc<Self>, host: &Arc<dyn LinkHost>, key: &[u8; 32], token: &str, sealed: &str) {
        use crate::wache::{wache, Stufe};
        let Some(plain) = open(key, sealed) else {
            // Der Briefkasten-Name ist geheim; wer hier etwas Unlesbares einwirft, probiert etwas aus
            wache().melden(Stufe::Mittel, "fremde_nachricht", "Fernverbindung (ntfy.sh, Absender unbekannt)", "Im geheimen Briefkasten lag eine Nachricht mit falschem Schlüssel (ignoriert).");
            return;
        };
        let Ok(req) = serde_json::from_slice::<Value>(&plain) else { return };
        let id = req["id"].as_str().unwrap_or("").to_string();
        let age = chrono::Utc::now().timestamp() - req["zeit"].as_i64().unwrap_or(0);
        if id.is_empty() || age.abs() > MAX_AGE_SECS {
            return;
        }
        if !self.first_time(&id) {
            wache().melden(Stufe::Mittel, "wiederholte_anfrage", "Fernverbindung (ntfy.sh)", "Eine mitgeschnittene Anfrage wurde nochmal eingeworfen (ignoriert).");
            return;
        }
        let method = req["method"].as_str().unwrap_or("GET").to_string();
        let path = req["path"].as_str().unwrap_or("").to_string();
        let auth = format!("Bearer {token}");
        let resp = self.link.handle(host.as_ref(), &method, &path, Some(&auth), &req["body"]).await;
        if req["antwort"].as_bool() == Some(false) {
            return;
        }
        let answer = json!({"typ": "antwort", "id": id, "status": resp.status, "body": resp.body});
        if let Err(e) = self.send_to_phone(&answer).await {
            log::warn!("Fernverbindung Antwort: {e}");
        }
    }

    /// Unter welchem Namen die App `kunde` jetzt abholt (nach einem Abriss zieht sie auf einen neuen Pfad um).
    fn brille_ziel(&self, kunde: &str) -> String {
        let umzuege = self.brille_umzuege.lock().unwrap_or_else(|e| e.into_inner());
        let mut ziel = kunde.to_string();
        for _ in 0..8 {
            match umzuege.iter().rev().find(|(alt, _)| *alt == ziel) {
                Some((_, neu)) => ziel = neu.clone(),
                None => break,
            }
        }
        ziel
    }

    fn brille_umzug(&self, alt: &str, neu: &str) {
        if alt.is_empty() || alt == neu {
            return;
        }
        let mut umzuege = self.brille_umzuege.lock().unwrap_or_else(|e| e.into_inner());
        umzuege.push_back((alt.to_string(), neu.to_string()));
        if umzuege.len() > 32 {
            umzuege.pop_front();
        }
    }

    /// Schickt einen Text durch das Rohr. Fertig ist es erst, wenn die andere Seite ihn abgeholt hat.
    async fn rohr_senden(&self, url: &str, body: &str) -> Result<(), String> {
        let beginn = tokio::time::Instant::now();
        // Große Nachrichten (Novas Stimme) brauchen auf langsamer Leitung länger
        let ende = beginn + Duration::from_millis(15_000 + body.len() as u64 / 15);
        loop {
            let anfrage = self.brille_client.post(url).header("Content-Type", "text/plain").body(body.to_string()).send();
            let mut resp = match tokio::time::timeout(Duration::from_secs(10), anfrage).await {
                Ok(Ok(r)) => r,
                Ok(Err(e)) => return Err(format!("Leitung zur Brille: {e}")),
                Err(_) => return Err("Die Brille holt nicht ab".into()),
            };
            if resp.status().as_u16() == 400 {
                // Auf diesem Pfad sendet gerade schon jemand: kurz warten, nochmal
                if beginn.elapsed() > BRILLE_WARTE {
                    return Err("Die Brille holt nicht ab".into());
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            if !resp.status().is_success() {
                return Err(format!("Leitung zur Brille: {}", resp.status()));
            }
            // Die Antwort kommt zeilenweise: erst „wartet auf den Empfänger“, und sobald die Brille abholt, geht es weiter
            let mut bisher = String::new();
            loop {
                let zeilen = bisher.lines().filter(|z| !z.trim().is_empty()).count();
                let frist = if zeilen < 2 { beginn + BRILLE_WARTE } else { ende };
                match tokio::time::timeout_at(frist, resp.chunk()).await {
                    Ok(Ok(Some(c))) => bisher.push_str(&String::from_utf8_lossy(&c)),
                    Ok(Ok(None)) => break,
                    Ok(Err(e)) => return Err(format!("Leitung zur Brille abgerissen: {e}")),
                    Err(_) if zeilen < 2 => return Err("Die Brille holt nicht ab".into()),
                    Err(_) => return Err("Leitung zur Brille zu langsam".into()),
                }
            }
            if bisher.contains("[ERROR]") {
                return Err("Leitung zur Brille abgerissen".into());
            }
            return Ok(());
        }
    }

    /// Schickt etwas verschlüsselt an eine offene Brillen-App (`kunde` = ihr Name aus „von“).
    async fn send_to_glasses(&self, token: &str, kunde: &str, value: &Value) -> Result<(), String> {
        let k = brille_keys(token);
        let body = seal(&k.key, value.to_string().as_bytes());
        // Der Reihe nach: Auf einem Pfad darf nur einer gleichzeitig senden
        let reihe = {
            let mut reihen = self.brille_reihen.lock().unwrap_or_else(|e| e.into_inner());
            if reihen.len() > 32 {
                reihen.retain(|_, r| Arc::strong_count(r) > 1);
            }
            reihen.entry(kunde.to_string()).or_default().clone()
        };
        let _dran = reihe.lock().await;
        let mut ziel = self.brille_ziel(kunde);
        loop {
            let url = format!("{}/{}{}", self.brille_base, k.handy_topic, ziel);
            match self.rohr_senden(&url, &body).await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    // Die App ist inzwischen umgezogen (neuer Pfad nach einem Abriss)? Dann dorthin.
                    let neu = self.brille_ziel(kunde);
                    if neu == ziel {
                        log::warn!("Brille: „{}“ nicht zugestellt: {e}", value["typ"].as_str().unwrap_or("?"));
                        return Err(e);
                    }
                    ziel = neu;
                }
            }
        }
    }

    fn brille_token(&self) -> String {
        self.link.brille_web_schluessel(false).unwrap_or_default()
    }

    /// Eine Nachricht der Brillen-Web-App: `{id, zeit, von, art: "hallo" | "frage", text}`.
    /// `von` = Name der offenen App; dorthin gehen die Antworten.
    async fn on_glasses(self: &Arc<Self>, host: &Arc<dyn LinkHost>, token: &str, sealed: &str) {
        use crate::wache::{wache, Stufe};
        // Link inzwischen erneuert? Dann gilt der alte Schlüssel nicht mehr.
        if self.brille_token() != token {
            return;
        }
        let key = brille_keys(token).key;
        let Some(plain) = open(&key, sealed) else {
            wache().melden(Stufe::Mittel, "fremde_nachricht", "Brille (Leitung über ppng.io, Absender unbekannt)", "Über die geheime Leitung der Brille kam eine Nachricht mit falschem Schlüssel (ignoriert).");
            return;
        };
        let Ok(req) = serde_json::from_slice::<Value>(&plain) else {
            return;
        };
        let id = req["id"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(64)
            .collect::<String>();
        let age = chrono::Utc::now().timestamp() - req["zeit"].as_i64().unwrap_or(0);
        if id.is_empty() || age.abs() > MAX_AGE_SECS {
            return;
        }
        // Wohin die Antwort geht. Ohne Absender kann niemand sie abholen.
        let name = |v: &Value| v.as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect::<String>();
        let von = name(&req["von"]);
        if von.is_empty() {
            return;
        }
        let von = von.as_str();
        self.brille_zuletzt.store(chrono::Utc::now().timestamp_millis(), std::sync::atomic::Ordering::SeqCst);
        if !self.first_time(&format!("b:{id}")) {
            // Die Brille schickt eine Frage einmal nach, wenn die Bestätigung ausblieb: nochmal bestätigen,
            // nicht nochmal bearbeiten. Alles andere Doppelte ist verdächtig.
            if self.seen_age(&format!("b:{id}")).is_some_and(|s| s < 30) {
                if (req["art"] == "frage" && req["weck"] != true) || req["art"] == "discord" {
                    let _ = self.send_to_glasses(token, von, &json!({"typ": "angekommen", "id": id})).await;
                }
                return;
            }
            wache().melden(
                Stufe::Mittel,
                "wiederholte_anfrage",
                "Brille (Leitung über ppng.io)",
                "Eine mitgeschnittene Brillen-Anfrage kam nochmal (ignoriert).",
            );
            return;
        }
        let answer = match req["art"].as_str().unwrap_or("frage") {
            "hallo" => {
                // Nach einem Abriss holt die App unter neuem Namen ab: Antworten, die noch unterwegs sind, dorthin
                self.brille_umzug(&name(&req["vorher"]), von);
                *self.brille_kunde.lock().unwrap_or_else(|e| e.into_inner()) = von.to_string();
                // „kann“: was dieser PC versteht. Ohne „weck“ (Nova vor 0.67.4) schaltet die Brille das Zuhören nicht ein.
                // „discord“ nur, wenn Novas Discord-Bot verbunden ist (dann zeigt die Brille den Knopf dafür).
                let mut kann = vec!["weck", "rohr"];
                if !self.discord_token().is_empty() {
                    kann.push("discord");
                }
                // „direkt“: Die Brille darf selbst mit Google sprechen (schnell, auch ohne PC). Steht hier ausdrücklich
                // „direkt: false“, löscht die Brille einen früher erhaltenen Schlüssel wieder.
                let direkt = self.direkt_paket().is_some();
                if direkt {
                    kann.push("direkt");
                }
                json!({"typ": "da", "id": id, "pc": std::env::var("COMPUTERNAME").unwrap_or_default(), "kann": kann, "direkt": direkt})
            }
            // Die Brille holt sich, was sie für den direkten Weg braucht
            "direkt" => match self.direkt_paket() {
                Some(mut p) => {
                    p["typ"] = json!("direkt");
                    p["id"] = json!(id);
                    p
                }
                None => json!({"typ": "direkt", "id": id, "aus": true}),
            },
            // Was auf dem direkten Weg geredet wurde, merkt sich Nova am PC (keine Antwort nötig)
            "merken" => {
                let kurz = |v: &Value| v.as_str().unwrap_or("").trim().chars().take(2000).collect::<String>();
                let (du, nova) = (kurz(&req["du"]), kurz(&req["nova"]));
                let name = self.link.settings.read().map(|s| s.user_name.clone()).unwrap_or_default();
                if !du.is_empty() {
                    let _ = self.link.memory.log(&format!("{name} (Brille)"), &du);
                }
                if !nova.is_empty() {
                    let _ = self.link.memory.log("Nova (Brille)", &nova);
                    *self.brille_letzte.lock().unwrap_or_else(|e| e.into_inner()) = nova;
                }
                return;
            }
            // Die Brille möchte Discord zeigen (Knopf, oder Kneifen nach Novas Ansage)
            "discord" => {
                self.brille_discord_frage_bis.store(0, std::sync::atomic::Ordering::SeqCst);
                // Gleich Bescheid geben: Das Holen bei Discord kann ein paar Sekunden dauern
                let _ = self.send_to_glasses(token, von, &json!({"typ": "angekommen", "id": id})).await;
                self.discord_ansicht(&id).await
            }
            _ => {
                // Freihändig („Hey Nova“): Die Brille schickt jeden gehörten Satz. Der PC entscheidet, ob er gemeint
                // ist, und bleibt sonst still.
                let weck = req["weck"] == true;
                if !weck {
                    // Sofort Bescheid geben, dass der PC die Frage hat – die Brille zeigt dann „denkt …“
                    let _ = self.send_to_glasses(token, von, &json!({"typ": "angekommen", "id": id})).await;
                }
                let mut text = req["text"].as_str().unwrap_or("").to_string();
                // Gesprochen (Brillen-Mikrofon): erst verstehen, dann zeigen, was Nova gehört hat
                let ulaw = req["ulaw"].as_str().filter(|w| !w.is_empty());
                if let Some(audio) = ulaw.or(req["wav"].as_str().filter(|w| !w.is_empty())) {
                    // Wann hat er angefangen zu reden? (µ-law: 16 000 Bytes je Sekunde, base64 = 4 Zeichen je 3 Bytes)
                    let dauer_ms = if ulaw.is_some() { audio.len() as i64 * 3 / 4 / 16 } else { 0 };
                    let beginn = chrono::Utc::now().timestamp_millis() - dauer_ms;
                    // Der Reihe nach: Die Bitte direkt nach „Hey Nova“ darf nicht vor dem „Hey Nova“ entschieden werden
                    let reihe = if weck { Some(self.brille_reihe.lock().await) } else { None };
                    text = match self.link.brille_hoeren(audio, ulaw.is_some()).await {
                        Ok(t) => t,
                        Err(e) => {
                            log::warn!("Brille hören: {e}");
                            String::new()
                        }
                    };
                    // Nova hat eben gefragt „Soll ich Discord öffnen?“: Dann ist „Ja“ die Antwort, auch ohne Anrede
                    let gefragt = weck && beginn < self.brille_discord_frage_bis.load(std::sync::atomic::Ordering::SeqCst);
                    if let (true, Some(ja)) = (gefragt, crate::brille_discord::ja_nein(&text)) {
                        self.brille_discord_frage_bis.store(0, std::sync::atomic::Ordering::SeqCst);
                        drop(reihe);
                        // Erst zeigen, was Nova gehört hat: Das Holen bei Discord dauert einen Moment
                        let _ = self.send_to_glasses(token, von, &json!({"typ": "gehoert", "id": id, "text": text})).await;
                        let antwort = if ja {
                            self.discord_ansicht(&id).await
                        } else {
                            let mut a = json!({"typ": "antwort", "id": id, "antwort": "Okay."});
                            if let Some((ton, art)) = self.link.brille_ton("Okay.").await {
                                a["ton"] = json!(ton);
                                a["ton_art"] = json!(art);
                            }
                            a
                        };
                        if let Err(e) = self.send_to_glasses(token, von, &antwort).await {
                            log::warn!("Brille Discord: {e}");
                        }
                        return;
                    }
                    if weck && !text.is_empty() {
                        use std::sync::atomic::Ordering::SeqCst;
                        let letzte = self.brille_letzte.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        // Nova hat eben „Ja?“ gesagt: Dieser Satz ist die Bitte, auch wenn die Brille das „Ja?“
                        // beim Abschicken noch nicht hatte.
                        let wach = beginn < self.brille_wach_bis.load(SeqCst);
                        let bitte = match self.link.brille_angesprochen(&text, false, &letzte).await {
                            Some(b) => Some(b),
                            None if wach => Some(text.clone()),
                            // Direkt nach einer Antwort: Redet er noch mit Nova?
                            None if req["folge"] == true => self.link.brille_angesprochen(&text, true, &letzte).await,
                            None => None,
                        };
                        match bitte {
                            None => return,
                            // Nur „Hey Nova“: Nova horcht auf, die Bitte kommt im nächsten Satz
                            Some(bitte) if bitte.is_empty() => {
                                self.brille_wach_bis.store(chrono::Utc::now().timestamp_millis() + BRILLE_WACH_MS, SeqCst);
                                let _ = self.send_to_glasses(token, von, &json!({"typ": "ja", "id": id})).await;
                                return;
                            }
                            Some(bitte) => {
                                self.brille_wach_bis.store(0, SeqCst);
                                text = bitte;
                            }
                        }
                    }
                    drop(reihe);
                    if text.is_empty() {
                        if !weck {
                            let nicht = json!({"typ": "fehler", "id": id, "fehler": "Ich habe dich nicht verstanden. Nochmal?"});
                            let _ = self.send_to_glasses(token, von, &nicht).await;
                        }
                        return;
                    }
                    let _ = self.send_to_glasses(token, von, &json!({"typ": "gehoert", "id": id, "text": text})).await;
                }
                let bild = req["bild"].as_str().filter(|b| !b.is_empty());
                // „Öffne Discord“ (oder getippt „Ja“ auf Novas Frage): Das zeigt die Brille selbst, ohne Umweg über Nova
                if bild.is_none() {
                    if let Some(antwort) = self.discord_bitte(&id, &text, chrono::Utc::now().timestamp_millis()).await {
                        if let Err(e) = self.send_to_glasses(token, von, &antwort).await {
                            log::warn!("Brille Discord: {e}");
                        }
                        return;
                    }
                }
                // Freihändig „Was siehst du?“: Die Brille soll erst ein Foto machen und damit nochmal fragen
                if weck && bild.is_none() && crate::brille::will_sehen(&text) {
                    let _ = self.send_to_glasses(token, von, &json!({"typ": "foto", "id": id, "text": text})).await;
                    return;
                }
                // Mit Foto (Brillen-Kamera): eine freie KI, die sehen kann; sonst Nova selbst
                let ergebnis = match bild {
                    Some(bild) => self.link.brille_sehen(bild, &text).await,
                    None => self.link.brille_frage(host.as_ref(), &text).await,
                };
                match ergebnis {
                    Ok(a) => {
                        let mut a: String = a.trim().to_string();
                        if a.chars().count() > BRILLE_MAX_ANTWORT {
                            a = a.chars().take(BRILLE_MAX_ANTWORT).collect::<String>() + " …";
                        }
                        *self.brille_letzte.lock().unwrap_or_else(|e| e.into_inner()) = a.clone();
                        let mut antwort = json!({"typ": "antwort", "id": id, "antwort": a});
                        // Mit Novas eigener Stimme, wenn die Brille das möchte (sonst liest sie selbst vor)
                        if req["ton"] == true {
                            if let Some((ton, art)) = self.link.brille_ton(&a).await {
                                antwort["ton"] = json!(ton);
                                antwort["ton_art"] = json!(art);
                            }
                        }
                        antwort
                    }
                    Err(e) => json!({"typ": "fehler", "id": id, "fehler": e}),
                }
            }
        };
        if let Err(e) = self.send_to_glasses(token, von, &answer).await {
            log::warn!("Brille Antwort: {e}");
            // Mit Stimme zu groß für eine langsame Leitung? Dann wenigstens den Text schicken,
            // die Brille liest ihn selbst vor.
            if answer.get("ton").is_some() {
                let mut ohne = answer.clone();
                if let Some(o) = ohne.as_object_mut() {
                    o.remove("ton");
                    o.remove("ton_art");
                }
                if let Err(e) = self.send_to_glasses(token, von, &ohne).await {
                    log::warn!("Brille Antwort ohne Ton: {e}");
                }
            }
        }
    }

    /// Hört dauerhaft auf den PC-Briefkasten des Handys (verbindet sich bei Abbrüchen neu).
    pub async fn run(self: Arc<Self>, host: Arc<dyn LinkHost>) {
        self.listen(host).await
    }

    /// Holt dauerhaft ab, was die Brillen-Web-App (Meta Ray-Ban Display) durch das Rohr schickt.
    /// Die Anfrage bleibt offen, bis die Brille etwas sendet; danach gleich die nächste.
    pub async fn run_brille(self: Arc<Self>, host: Arc<dyn LinkHost>) {
        // Nebenher: Neues von Discord ansagen, solange die Brillen-App offen ist
        // (in den Tests wird `discord_runde` von Hand aufgerufen)
        let wache = self.clone();
        #[cfg(not(test))]
        tokio::spawn(async move {
            let mut stand = DiscordStand::default();
            loop {
                let pause = wache.discord_runde(&mut stand).await;
                tokio::time::sleep(pause).await;
            }
        });
        #[cfg(test)]
        drop(wache);
        let mut pause = 1;
        let mut besetzt = 0;
        loop {
            let token = self.brille_token();
            if token.is_empty() {
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
            let k = brille_keys(&token);
            let anfrage = self.brille_client.get(format!("{}/{}", self.brille_base, k.pc_topic)).send();
            tokio::pin!(anfrage);
            let antwort = loop {
                tokio::select! {
                    r = &mut anfrage => break Some(r),
                    // Brillen-Link erneuert: sofort auf den neuen Pfad wechseln.
                    // (Sonst bleibt die Anfrage stehen: Jedes Neuaufbauen könnte eine Nachricht verschlucken.)
                    _ = tokio::time::sleep(Duration::from_secs(2)) => if self.brille_token() != token { break None },
                }
            };
            let mut resp = match antwort {
                None => continue,
                Some(Ok(r)) if r.status().is_success() => r,
                Some(Ok(r)) if r.status().as_u16() == 400 => {
                    // Auf diesem Pfad holt schon jemand ab: ein zweites Nova mit demselben Brillen-Link, oder der
                    // Dienst hat unsere alte Anfrage noch nicht vergessen (PC war im Ruhezustand).
                    besetzt += 1;
                    if besetzt == 5 {
                        log::warn!("Brille: Auf der Leitung holt schon jemand ab (läuft Nova doppelt?)");
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
                Some(Ok(r)) => {
                    log::warn!("Brille: Leitung meldet {}", r.status());
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    continue;
                }
                Some(Err(e)) => {
                    log::warn!("Brille: Leitung {e}");
                    tokio::time::sleep(Duration::from_secs(pause)).await;
                    pause = (pause * 2).min(15);
                    continue;
                }
            };
            pause = 1;
            besetzt = 0;
            // Ganz lesen (Ton und Fotos sind groß), aber nicht endlos
            let mut roh: Vec<u8> = vec![];
            let ganz = loop {
                match tokio::time::timeout(Duration::from_secs(30), resp.chunk()).await {
                    Ok(Ok(Some(c))) => {
                        roh.extend_from_slice(&c);
                        if roh.len() > 6_000_000 {
                            break false;
                        }
                    }
                    Ok(Ok(None)) => break true,
                    _ => break false,
                }
            };
            if !ganz {
                continue;
            }
            let text = String::from_utf8_lossy(&roh).to_string();
            log::info!("Brille: Nachricht abgeholt ({} Zeichen)", text.len());
            let (me, host, token) = (self.clone(), host.clone(), token.clone());
            tokio::spawn(async move { me.on_glasses(&host, &token, &text).await });
        }
    }

    async fn listen(self: Arc<Self>, host: Arc<dyn LinkHost>) {
        let mut since = chrono::Utc::now().timestamp().to_string();
        loop {
            let token = self.token();
            if token.is_empty() {
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
            let k = keys(&token);
            let url = format!("{}/{}/json?since={since}", self.base, k.pc_topic);
            let resp = match self.client.get(&url).send().await {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => {
                    log::warn!("Fernverbindung: {}", r.status());
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
                Err(e) => {
                    log::warn!("Fernverbindung: {e}");
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    continue;
                }
            };
            self.connected.store(true, Ordering::SeqCst);
            let mut resp = resp;
            let mut buf: Vec<u8> = vec![];
            loop {
                // ntfy schickt spätestens alle ~55 s ein „keepalive“; bleibt alles still, ist die Leitung tot
                let chunk = match tokio::time::timeout(Duration::from_secs(120), resp.chunk()).await
                {
                    Ok(Ok(Some(c))) => c,
                    _ => break,
                };
                buf.extend_from_slice(&chunk);
                while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=pos).collect();
                    let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if msg["event"] != "message" {
                        continue;
                    }
                    if let Some(id) = msg["id"].as_str() {
                        since = id.to_string();
                    }
                    let Some(text) = self.message_text(&msg).await else {
                        continue;
                    };
                    let (me, host, key, token) = (self.clone(), host.clone(), k.key, token.clone());
                    tokio::spawn(async move { me.on_request(&host, &key, &token, &text).await });
                }
            }
            self.connected.store(false, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open() {
        let k = keys("abc");
        assert!(k.pc_topic.starts_with("nova") && k.pc_topic.len() == 28 && k.pc_topic != k.handy_topic);
        let s = seal(&k.key, b"hallo");
        assert_eq!(open(&k.key, &s).unwrap(), b"hallo");
        assert!(open(&keys("andere").key, &s).is_none());
    }

    /// Feste Werte, die auch der Test in der App (RelayTest.kt) prüft – beide Seiten müssen gleich rechnen.
    #[test]
    fn same_as_app() {
        let k = keys("0123456789abcdef");
        assert_eq!(k.pc_topic, KNOWN_PC_TOPIC);
        assert_eq!(open(&k.key, KNOWN_SEALED).unwrap(), b"Nova");
    }

    /// Nachgebauter ntfy-Server (nur das, was Nova braucht): POST /thema, GET /thema/json als Strom.
    async fn fake_ntfy() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::sync::broadcast;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, _) = broadcast::channel::<(String, String)>(100);
        tokio::spawn(async move {
            let mut n = 0;
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let tx = tx.clone();
                n += 1;
                let id = n;
                tokio::spawn(async move {
                    let mut raw = vec![];
                    let mut buf = [0u8; 4096];
                    let (head, body) = loop {
                        let k = sock.read(&mut buf).await.unwrap();
                        raw.extend_from_slice(&buf[..k]);
                        if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw[..p]).to_string();
                            let len: usize = head
                                .lines()
                                .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                                .unwrap_or(0);
                            while raw.len() < p + 4 + len {
                                let k = sock.read(&mut buf).await.unwrap();
                                raw.extend_from_slice(&buf[..k]);
                            }
                            break (head, String::from_utf8_lossy(&raw[p + 4..p + 4 + len]).to_string());
                        }
                    };
                    let mut first = head.lines().next().unwrap().split_whitespace();
                    let (method, path) = (first.next().unwrap().to_string(), first.next().unwrap().to_string());
                    let topic = path.trim_start_matches('/').split(['/', '?']).next().unwrap().to_string();
                    if method == "POST" {
                        let _ = tx.send((topic, body));
                        sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
                    } else {
                        let mut rx = tx.subscribe();
                        sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n").await.unwrap();
                        sock.write_all(b"{\"event\":\"open\"}\n").await.unwrap();
                        let mut m = 0;
                        while let Ok((t, msg)) = rx.recv().await {
                            if t == topic {
                                m += 1;
                                let line = json!({"id": format!("{id}-{m}"), "event": "message", "message": msg}).to_string() + "\n";
                                if sock.write_all(line.as_bytes()).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
            }
        });
        base
    }

    /// Nachgebauter Piping Server (nur das, was Nova braucht): POST /pfad und GET /pfad werden miteinander
    /// verbunden, wer zuerst da ist, wartet. Je Pfad ein Sender und ein Empfänger, sonst 400.
    /// Wer beim Warten auflegt, ist weg (wie beim echten Dienst).
    async fn fake_rohr() -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::sync::oneshot;
        #[derive(Default)]
        struct Pfad {
            empfaenger: Option<oneshot::Sender<String>>,
            sender: Option<(String, oneshot::Sender<()>)>,
        }
        enum Los {
            Fertig(String),
            Warte(oneshot::Receiver<String>),
            WarteSender(oneshot::Receiver<()>),
            Besetzt,
        }
        let pfade: Arc<Mutex<HashMap<String, Pfad>>> = Default::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let pfade = pfade.clone();
                tokio::spawn(async move {
                    let mut raw = vec![];
                    let mut buf = [0u8; 8192];
                    let (head, body) = loop {
                        let Ok(k) = sock.read(&mut buf).await else { return };
                        if k == 0 {
                            return;
                        }
                        raw.extend_from_slice(&buf[..k]);
                        if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw[..p]).to_string();
                            let len: usize = head
                                .lines()
                                .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                                .unwrap_or(0);
                            while raw.len() < p + 4 + len {
                                let Ok(k) = sock.read(&mut buf).await else { return };
                                if k == 0 {
                                    return;
                                }
                                raw.extend_from_slice(&buf[..k]);
                            }
                            break (head, String::from_utf8_lossy(&raw[p + 4..p + 4 + len]).to_string());
                        }
                    };
                    let mut first = head.lines().next().unwrap().split_whitespace();
                    let (method, path) = (first.next().unwrap().to_string(), first.next().unwrap().to_string());
                    let besetzt = b"HTTP/1.1 400 Bad Request\r\nContent-Length: 8\r\nConnection: close\r\n\r\n[ERROR]\n";
                    if method == "POST" {
                        let los = {
                            let mut p = pfade.lock().unwrap();
                            let e = p.entry(path).or_default();
                            let wartet_schon = e.sender.as_ref().is_some_and(|(_, fertig)| !fertig.is_closed());
                            match e.empfaenger.take().map(|tx| tx.send(body.clone())) {
                                Some(Ok(())) => Los::Fertig(String::new()),
                                _ if wartet_schon => Los::Besetzt,
                                _ => {
                                    let (tx, rx) = oneshot::channel();
                                    e.sender = Some((body, tx));
                                    Los::WarteSender(rx)
                                }
                            }
                        };
                        if matches!(los, Los::Besetzt) {
                            let _ = sock.write_all(besetzt).await;
                            return;
                        }
                        let kopf = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n[INFO] Waiting for 1 receiver(s)...\n";
                        if sock.write_all(kopf).await.is_err() {
                            return;
                        }
                        if let Los::WarteSender(rx) = los {
                            tokio::select! {
                                r = rx => if r.is_err() { return },
                                // Der Sender hat aufgelegt: Seine Nachricht verfällt
                                _ = sock.read(&mut buf) => return,
                            }
                        }
                        let _ = sock.write_all(b"[INFO] A receiver was connected.\n[INFO] Start sending to 1 receiver(s)!\n[INFO] Sent successfully!\n").await;
                    } else {
                        let los = {
                            let mut p = pfade.lock().unwrap();
                            let e = p.entry(path).or_default();
                            // Ein Sender, der inzwischen aufgelegt hat, zählt nicht
                            let wartend = e.sender.take().and_then(|(body, fertig)| fertig.send(()).ok().map(|_| body));
                            match wartend {
                                Some(body) => Los::Fertig(body),
                                None if e.empfaenger.as_ref().is_some_and(|tx| !tx.is_closed()) => Los::Besetzt,
                                None => {
                                    let (tx, rx) = oneshot::channel();
                                    e.empfaenger = Some(tx);
                                    Los::Warte(rx)
                                }
                            }
                        };
                        let body = match los {
                            Los::Fertig(b) => b,
                            Los::Warte(rx) => tokio::select! {
                                r = rx => match r { Ok(b) => b, Err(_) => return },
                                // Der Empfänger hat aufgelegt
                                _ = sock.read(&mut buf) => return,
                            },
                            _ => {
                                let _ = sock.write_all(besetzt).await;
                                return;
                            }
                        };
                        let kopf = format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = sock.write_all(kopf.as_bytes()).await;
                        let _ = sock.write_all(body.as_bytes()).await;
                    }
                });
            }
        });
        base
    }

    /// So macht es die Brillen-Web-App: Fragen verschlüsselt ins Rohr zum PC, Antworten unter dem eigenen Namen abholen.
    struct Brille {
        base: String,
        k: Keys,
        von: String,
        client: reqwest::Client,
    }

    impl Brille {
        fn neu(base: &str, token: &str, von: &str) -> Self {
            Self { base: base.to_string(), k: brille_keys(token), von: von.to_string(), client: reqwest::Client::new() }
        }

        /// Fertig, sobald der PC die Nachricht abgeholt hat.
        async fn send(&self, mut req: Value) {
            req["von"] = json!(self.von);
            self.send_roh(seal(&self.k.key, req.to_string().as_bytes())).await;
        }

        async fn send_roh(&self, body: String) {
            let r = self.client.post(format!("{}/{}", self.base, self.k.pc_topic)).body(body).send().await.unwrap();
            assert!(r.status().is_success(), "{}", r.status());
            let text = tokio::time::timeout(Duration::from_secs(5), r.text()).await.expect("der PC holt nicht ab").unwrap();
            assert!(text.contains("Sent successfully"), "{text}");
        }

        /// Die nächste Antwort des PCs.
        async fn next(&self) -> Value {
            self.next_in(5).await
        }

        async fn next_in(&self, sekunden: u64) -> Value {
            let url = format!("{}/{}{}", self.base, self.k.handy_topic, self.von);
            let r = tokio::time::timeout(Duration::from_secs(sekunden), self.client.get(url).send()).await.expect("keine Antwort vom PC").unwrap();
            let text = r.text().await.unwrap();
            serde_json::from_slice::<Value>(&open(&self.k.key, &text).unwrap()).unwrap()
        }
    }

    #[tokio::test]
    async fn roundtrip_over_relay() {
        let _serial = crate::link::tests::SERIAL.lock().await;
        use crate::db::Db;
        use crate::handy::Device;
        use crate::memory::Memory;
        use crate::settings::Settings;
        use async_trait::async_trait;
        use std::sync::RwLock;
        struct Host;
        #[async_trait]
        impl LinkHost for Host {
            fn location(&self) -> Device {
                Device::Pc
            }
            fn since(&self) -> i64 {
                7
            }
            async fn switch(&self, _: Device) -> String {
                String::new()
            }
            async fn ask(&self, _: &str) -> String {
                String::new()
            }
            fn tool_definitions(&self) -> Vec<Value> {
                vec![]
            }
            async fn tool(&self, _: &str, _: &Value) -> (String, bool) {
                (String::new(), false)
            }
            fn calendar(&self, _: i64) -> Value {
                json!([])
            }
        }
        let base = fake_ntfy().await;
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { handy_token: "geheim".into(), ..Default::default() };
        let link = Arc::new(Link::new(Arc::new(RwLock::new(s)), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap())));
        let relay = Relay::new(&base, link.clone());
        tokio::spawn(relay.clone().run(Arc::new(Host)));
        // So macht es das Handy: Antwort-Briefkasten abonnieren, Anfrage verschlüsselt einwerfen
        let k = keys("geheim");
        let client = reqwest::Client::new();
        let mut sub = client.get(format!("{base}/{}/json", k.handy_topic)).send().await.unwrap();
        for _ in 0..50 {
            if relay.connected.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let req = json!({"id": "r1", "zeit": chrono::Utc::now().timestamp(), "method": "GET", "path": "/status", "body": null});
        client.post(format!("{base}/{}", k.pc_topic)).body(seal(&k.key, req.to_string().as_bytes())).send().await.unwrap();
        async fn next(sub: &mut reqwest::Response, buf: &mut Vec<u8>, key: &[u8; 32]) -> Value {
            loop {
                if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=pos).collect();
                    let m: Value = serde_json::from_slice(&line).unwrap();
                    if m["event"] == "message" {
                        return serde_json::from_slice::<Value>(&open(key, m["message"].as_str().unwrap()).unwrap()).unwrap();
                    }
                    continue;
                }
                let chunk = tokio::time::timeout(Duration::from_secs(5), sub.chunk()).await.unwrap().unwrap().unwrap();
                buf.extend_from_slice(&chunk);
            }
        }
        let mut buf = vec![];
        let answer = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!(answer["typ"], "antwort");
        assert_eq!(answer["id"], "r1");
        assert_eq!(answer["body"]["ort"], "pc");
        assert_eq!(answer["body"]["seit"], 7);
        relay.push_event(json!({"art": "ort", "ort": "handy"}));
        let ev = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!((ev["typ"].as_str(), ev["ort"].as_str()), (Some("ereignis"), Some("handy")));
    }

    /// So macht es die Brillen-Web-App: Antworten abonnieren, Frage verschlüsselt einwerfen.
    #[tokio::test]
    async fn brille_roundtrip() {
        let _serial = crate::link::tests::SERIAL.lock().await;
        use crate::db::Db;
        use crate::handy::Device;
        use crate::memory::Memory;
        use crate::settings::Settings;
        use async_trait::async_trait;
        use std::sync::RwLock;
        struct Host;
        #[async_trait]
        impl LinkHost for Host {
            fn location(&self) -> Device {
                Device::Pc
            }
            fn since(&self) -> i64 {
                0
            }
            async fn switch(&self, _: Device) -> String {
                String::new()
            }
            async fn ask(&self, t: &str) -> String {
                format!("ECHO {}", t.lines().last().unwrap_or(""))
            }
            fn tool_definitions(&self) -> Vec<Value> {
                vec![]
            }
            async fn tool(&self, _: &str, _: &Value) -> (String, bool) {
                (String::new(), false)
            }
            fn calendar(&self, _: i64) -> Value {
                json!([])
            }
        }
        let rohr = fake_rohr().await;
        let dir = tempfile::tempdir().unwrap();
        let link = Arc::new(Link::new(
            Arc::new(RwLock::new(Settings::default())),
            dir.path().join("s.json"),
            Memory::new(Db::in_memory().unwrap()),
        ));
        let url = link.brille_web_link(false).unwrap();
        let token = url.split("#k=").nth(1).unwrap().to_string();
        assert_eq!(token.len(), 48);
        assert_eq!(
            link.brille_web_link(false).unwrap(),
            url,
            "Link bleibt gleich"
        );
        let relay = Relay::mit_rohr("http://127.0.0.1:9", &rohr, link.clone());
        tokio::spawn(relay.clone().run_brille(Arc::new(Host)));
        let b = Brille::neu(&rohr, &token, "brille1");
        let now = chrono::Utc::now().timestamp();
        b.send(json!({"id": "h1", "zeit": now, "art": "hallo"})).await;
        let da = b.next().await;
        assert_eq!(da["typ"], "da");
        assert!(da["kann"].as_array().unwrap().contains(&json!("weck")));
        b.send(json!({"id": "f1", "zeit": now, "art": "frage", "text": "Wie spät ist es?"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        let a = b.next().await;
        assert_eq!(
            (a["typ"].as_str(), a["id"].as_str()),
            (Some("antwort"), Some("f1"))
        );
        assert_eq!(a["antwort"], "ECHO Wie spät ist es?");
        // Nachgeschickt (die Bestätigung kam bei der Brille nicht an): nochmal bestätigt, nicht nochmal beantwortet
        b.send(json!({"id": "f1", "zeit": now, "art": "frage", "text": "Wie spät ist es?"})).await;
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["id"].as_str()), (Some("angekommen"), Some("f1")));
        // Zu alt: keine Antwort. Danach kommt nur die nächste echte Frage durch.
        b.send(json!({"id": "alt", "zeit": now - 600, "art": "frage", "text": "alt"})).await;
        // Mit dem Handy-Schlüssel (oder einem alten Brillen-Link) kommt nichts durch
        b.send_roh(seal(&keys(&token).key, b"{}")).await;
        // Ohne Absender kann niemand die Antwort abholen
        b.send_roh(seal(&b.k.key, json!({"id": "ohne", "zeit": now, "art": "frage", "text": "ohne"}).to_string().as_bytes())).await;
        b.send(json!({"id": "f2", "zeit": now, "art": "frage", "text": "zwei"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        assert_eq!(b.next().await["antwort"], "ECHO zwei");
        // Eine zweite offene App (Vorschau am PC) bekommt ihre eigenen Antworten
        let b2 = Brille::neu(&rohr, &token, "vorschau");
        b2.send(json!({"id": "f3", "zeit": now, "art": "frage", "text": "drei"})).await;
        assert_eq!(b2.next().await["typ"], "angekommen");
        assert_eq!(b2.next().await["antwort"], "ECHO drei");
        // Umzug: Nach einem Abriss holt die App unter neuem Namen ab. Die Antwort auf eine Frage von vorher
        // kommt am neuen Pfad an (am alten holt niemand mehr ab).
        b.send(json!({"id": "f4", "zeit": now, "art": "frage", "text": "vier"})).await;
        let b_neu = Brille::neu(&rohr, &token, "brille2");
        b_neu.send(json!({"id": "h2", "zeit": now, "art": "hallo", "vorher": "brille1"})).await;
        let mut typen = vec![];
        for _ in 0..3 {
            // Die Bestätigung wartet erst am alten Pfad (dort holt niemand mehr ab) und kommt dann hierher
            let m = b_neu.next_in(15).await;
            typen.push(format!("{}:{}", m["typ"].as_str().unwrap(), m["id"].as_str().unwrap()));
            if m["typ"] == "antwort" {
                assert_eq!(m["antwort"], "ECHO vier");
            }
        }
        typen.sort();
        assert_eq!(typen, ["angekommen:f4", "antwort:f4", "da:h2"]);
        // Neuer Link: der alte Schlüssel gilt sofort nicht mehr
        let neu = link.brille_web_link(true).unwrap();
        assert_ne!(neu, url);
    }

    /// Der direkte Weg: Die Brille bekommt Schlüssel, Stimme und Gedächtnis; abgeschaltet oder ohne Schlüssel nicht.
    #[tokio::test]
    async fn brille_direkt() {
        let _serial = crate::link::tests::SERIAL.lock().await;
        use crate::db::Db;
        use crate::handy::Device;
        use crate::memory::Memory;
        use crate::settings::Settings;
        use async_trait::async_trait;
        use std::sync::RwLock;
        struct Host;
        #[async_trait]
        impl LinkHost for Host {
            fn location(&self) -> Device {
                Device::Pc
            }
            fn since(&self) -> i64 {
                0
            }
            async fn switch(&self, _: Device) -> String {
                String::new()
            }
            async fn ask(&self, t: &str) -> String {
                format!("ECHO {}", t.lines().last().unwrap_or(""))
            }
            fn tool_definitions(&self) -> Vec<Value> {
                vec![]
            }
            async fn tool(&self, _: &str, _: &Value) -> (String, bool) {
                (String::new(), false)
            }
            fn calendar(&self, _: i64) -> Value {
                json!([])
            }
        }
        let rohr = fake_rohr().await;
        let dir = tempfile::tempdir().unwrap();
        let settings = Arc::new(RwLock::new(Settings { user_name: "Varo".into(), ..Default::default() }));
        let link = Arc::new(Link::new(settings.clone(), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap())));
        for i in 0..70 {
            link.memory.remember(&format!("Merksatz {i}"), "über ihn").unwrap();
        }
        let token = link.brille_web_schluessel(false).unwrap();
        let relay = Relay::mit_rohr("http://127.0.0.1:9", &rohr, link.clone());
        tokio::spawn(relay.clone().run_brille(Arc::new(Host)));
        let b = Brille::neu(&rohr, &token, "brille1");
        let now = chrono::Utc::now().timestamp();
        // Ohne Google-Schlüssel: kein direkter Weg, und das steht ausdrücklich da
        b.send(json!({"id": "h1", "zeit": now, "art": "hallo"})).await;
        let da = b.next().await;
        assert!(!da["kann"].as_array().unwrap().contains(&json!("direkt")), "{da}");
        assert_eq!(da["direkt"], false);
        b.send(json!({"id": "d0", "zeit": now, "art": "direkt"})).await;
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["aus"].as_bool()), (Some("direkt"), Some(true)));
        assert!(m.get("key").is_none());
        // Mit Schlüssel: Die Brille bekommt ihn samt Name, Stimme und den neuesten 60 Merksätzen
        settings.write().unwrap().frei_google_key = " AIza-test ".into();
        b.send(json!({"id": "h2", "zeit": now, "art": "hallo"})).await;
        let da = b.next().await;
        assert!(da["kann"].as_array().unwrap().contains(&json!("direkt")), "{da}");
        assert_eq!(da["direkt"], true);
        b.send(json!({"id": "d1", "zeit": now, "art": "direkt"})).await;
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["id"].as_str(), m["key"].as_str()), (Some("direkt"), Some("d1"), Some("AIza-test")));
        assert_eq!((m["name"].as_str(), m["stimme"].as_str()), (Some("Varo"), Some("Charon")));
        let fakten = m["fakten"].as_array().unwrap();
        assert_eq!(fakten.len(), 60);
        assert_eq!(fakten[59], "[über ihn] Merksatz 69");
        assert_eq!(fakten[0], "[über ihn] Merksatz 10");
        // Was auf dem direkten Weg geredet wurde, landet im Gedächtnis am PC (ohne Antwort an die Brille)
        b.send(json!({"id": "m1", "zeit": now, "art": "merken", "du": "Hey Nova, wie spät ist es?", "nova": "Kurz nach acht."})).await;
        b.send(json!({"id": "f1", "zeit": now, "art": "frage", "text": "Hallo"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        assert_eq!(b.next().await["antwort"], "ECHO Hallo");
        let log = link.memory.log_since(0, 10).unwrap();
        let zeilen: Vec<String> = log.iter().map(|l| format!("{}: {}", l.role, l.text)).collect();
        assert!(zeilen.contains(&"Varo (Brille): Hey Nova, wie spät ist es?".to_string()), "{zeilen:?}");
        assert!(zeilen.contains(&"Nova (Brille): Kurz nach acht.".to_string()), "{zeilen:?}");
        // In den Einstellungen abgeschaltet: kein Schlüssel mehr, die Brille soll ihren löschen
        settings.write().unwrap().extra.insert("brille_direkt".into(), json!("aus"));
        b.send(json!({"id": "h3", "zeit": now, "art": "hallo"})).await;
        assert_eq!(b.next().await["direkt"], false);
        b.send(json!({"id": "d2", "zeit": now, "art": "direkt"})).await;
        let m = b.next().await;
        assert_eq!(m["aus"], true);
        assert!(m.get("key").is_none());
    }

    /// Discord auf der Brille: Nova sagt Neues an, „Ja“ öffnet die Ansicht, „Öffne Discord“ und der Knopf auch.
    #[tokio::test]
    async fn brille_discord() {
        let _serial = crate::link::tests::SERIAL.lock().await;
        use crate::brille_discord::tests::Falsch;
        use crate::db::Db;
        use crate::handy::Device;
        use crate::memory::Memory;
        use crate::settings::Settings;
        use async_trait::async_trait;
        use base64::Engine;
        use std::sync::atomic::Ordering::SeqCst;
        use std::sync::RwLock;
        struct Host;
        #[async_trait]
        impl LinkHost for Host {
            fn location(&self) -> Device {
                Device::Pc
            }
            fn since(&self) -> i64 {
                0
            }
            async fn switch(&self, _: Device) -> String {
                String::new()
            }
            async fn ask(&self, t: &str) -> String {
                format!("ECHO {}", t.lines().last().unwrap_or(""))
            }
            fn tool_definitions(&self) -> Vec<Value> {
                vec![]
            }
            async fn tool(&self, _: &str, _: &Value) -> (String, bool) {
                (String::new(), false)
            }
            fn calendar(&self, _: i64) -> Value {
                json!([])
            }
        }
        *crate::link::tests::BRILLE_TEST_TEXTE.lock().unwrap() = Some(["Ja.", "Nein."].iter().map(|t| t.to_string()).collect());
        *crate::link::tests::BRILLE_TEST_TON.lock().unwrap() = Some(("/w==".into(), "ulaw16".into()));
        let rohr = fake_rohr().await;
        let dir = tempfile::tempdir().unwrap();
        let settings = Arc::new(RwLock::new(Settings { discord_bot_token: "bot".into(), ..Default::default() }));
        let link = Arc::new(Link::new(settings.clone(), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap())));
        let token = link.brille_web_schluessel(false).unwrap();
        let relay = Relay::mit_rohr("http://127.0.0.1:9", &rohr, link.clone());
        let discord = Arc::new(Falsch::default());
        relay.set_discord(discord.clone());
        tokio::spawn(relay.clone().run_brille(Arc::new(Host)));
        let b = Brille::neu(&rohr, &token, "brille1");
        let now = chrono::Utc::now().timestamp();
        let mut stand = DiscordStand::default();
        discord.schreibe(100, "Max", "alt", false);
        // Die Brillen-App ist zu: Es wird gar nicht bei Discord nachgesehen
        relay.discord_runde(&mut stand).await;
        assert!(discord.abrufe.lock().unwrap().is_empty());
        b.send(json!({"id": "h1", "zeit": now, "art": "hallo"})).await;
        let da = b.next().await;
        assert!(da["kann"].as_array().unwrap().contains(&json!("discord")), "{da}");
        // Erste Runde: nur den Stand merken, nichts Altes ansagen
        assert_eq!(relay.discord_runde(&mut stand).await, DISCORD_TAKT);
        assert_eq!(relay.brille_discord_frage_bis.load(SeqCst), 0);
        // Jemand schreibt: Nova sagt es an, mit Stimme
        discord.schreibe(101, "Max", "Kommst du heute?", false);
        let (_, m) = tokio::join!(relay.discord_runde(&mut stand), b.next());
        assert_eq!((m["typ"].as_str(), m["quelle"].as_str()), (Some("meldung"), Some("discord")));
        assert_eq!(m["text"], "Max hat auf Discord geschrieben. Soll ich Discord öffnen?");
        assert_eq!(m["kurz"], "Max · #allgemein");
        assert_eq!((m["ton"].as_str(), m["ton_art"].as_str()), (Some("/w=="), Some("ulaw16")));
        // „Ja.“ ohne Anrede gilt jetzt als Antwort: Die Brille bekommt die Nachrichten
        let ulaw = base64::engine::general_purpose::STANDARD.encode(vec![0xffu8; 2000]);
        b.send(json!({"id": "w1", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["text"].as_str()), (Some("gehoert"), Some("Ja.")));
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["id"].as_str()), (Some("discord"), Some("w1")));
        let k = &m["kanaele"][0];
        assert_eq!((k["server"].as_str(), k["name"].as_str()), (Some("Mein Server"), Some("allgemein")));
        assert_eq!(k["nachrichten"][1]["text"], "Kommst du heute?");
        assert_eq!(k["nachrichten"][1]["wer"], "Max");
        assert_eq!(relay.brille_discord_frage_bis.load(SeqCst), 0, "die Frage ist beantwortet");
        // Gleich danach schreibt noch jemand: gesammelt, aber nicht schon wieder angesagt
        discord.schreibe(102, "Lena", "Ich auch", false);
        relay.discord_runde(&mut stand).await;
        assert_eq!(stand.wartend.len(), 1);
        // „Öffne Discord“ getippt oder diktiert, und der Knopf in der Brille
        b.send(json!({"id": "f1", "zeit": now, "art": "frage", "text": "Öffne Discord"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["kanaele"][0]["nachrichten"][2]["text"].as_str()), (Some("discord"), Some("Ich auch")));
        b.send(json!({"id": "d1", "zeit": now, "art": "discord"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        assert_eq!(b.next().await["typ"], "discord");
        // „Nein“ auf die Frage: Nova lässt es
        relay.brille_discord_frage_bis.store(chrono::Utc::now().timestamp_millis() + 30_000, SeqCst);
        b.send(json!({"id": "f2", "zeit": now, "art": "frage", "text": "Nein, später"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["antwort"].as_str()), (Some("antwort"), Some("Okay.")));
        // Dasselbe gesprochen: „Nein.“ ohne Anrede, Nova sagt „Okay.“ mit seiner Stimme
        relay.brille_discord_frage_bis.store(chrono::Utc::now().timestamp_millis() + 30_000, SeqCst);
        b.send(json!({"id": "w2", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        assert_eq!(b.next().await["text"], "Nein.");
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["antwort"].as_str(), m["ton"].as_str()), (Some("antwort"), Some("Okay."), Some("/w==")));
        assert_eq!(relay.brille_discord_frage_bis.load(SeqCst), 0);
        // Ohne offene Frage ist „Ja“ eine ganz normale Eingabe für Nova
        b.send(json!({"id": "f3", "zeit": now, "art": "frage", "text": "Ja"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        assert_eq!(b.next().await["antwort"], "ECHO Ja");
        // Ansagen abgeschaltet: Es wird nicht mehr nachgesehen
        settings.write().unwrap().extra.insert("brille_discord".into(), json!("aus"));
        let vorher = discord.abrufe.lock().unwrap().len();
        relay.discord_runde(&mut stand).await;
        assert_eq!(discord.abrufe.lock().unwrap().len(), vorher);
        assert!(stand.wartend.is_empty());
        // Discord am PC nicht verbunden: ehrlich sagen, und die Brille zeigt den Knopf nicht
        settings.write().unwrap().discord_bot_token = String::new();
        b.send(json!({"id": "d2", "zeit": now, "art": "discord"})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        let m = b.next().await;
        assert_eq!(m["typ"], "fehler");
        assert!(m["fehler"].as_str().unwrap().contains("noch nicht verbunden"), "{m}");
        b.send(json!({"id": "h2", "zeit": now, "art": "hallo"})).await;
        assert!(!b.next().await["kann"].as_array().unwrap().contains(&json!("discord")));
        *crate::link::tests::BRILLE_TEST_TEXTE.lock().unwrap() = None;
        *crate::link::tests::BRILLE_TEST_TON.lock().unwrap() = None;
    }

    /// Freihändig auf der Brille: nur Sätze mit „Hey Nova“ (oder direkt nach einer Antwort) werden beantwortet.
    #[tokio::test]
    async fn brille_freihand() {
        let _serial = crate::link::tests::SERIAL.lock().await;
        use crate::db::Db;
        use crate::handy::Device;
        use crate::memory::Memory;
        use crate::settings::Settings;
        use async_trait::async_trait;
        use base64::Engine;
        use std::sync::RwLock;
        struct Host;
        #[async_trait]
        impl LinkHost for Host {
            fn location(&self) -> Device {
                Device::Pc
            }
            fn since(&self) -> i64 {
                0
            }
            async fn switch(&self, _: Device) -> String {
                String::new()
            }
            async fn ask(&self, t: &str) -> String {
                format!("ECHO {}", t.lines().last().unwrap_or(""))
            }
            fn tool_definitions(&self) -> Vec<Value> {
                vec![]
            }
            async fn tool(&self, _: &str, _: &Value) -> (String, bool) {
                (String::new(), false)
            }
            fn calendar(&self, _: i64) -> Value {
                json!([])
            }
        }
        let texte = ["Das Wetter ist schön heute.", "Hey Nova", "Wie spät ist es?", "Ich gehe jetzt einkaufen.", "Nova, was siehst du?"];
        *crate::link::tests::BRILLE_TEST_TEXTE.lock().unwrap() = Some(texte.iter().map(|t| t.to_string()).collect());
        *crate::link::tests::BRILLE_TEST_TON.lock().unwrap() = Some(("/w==".into(), "ulaw16".into()));
        let rohr = fake_rohr().await;
        let dir = tempfile::tempdir().unwrap();
        let link = Arc::new(Link::new(Arc::new(RwLock::new(Settings::default())), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap())));
        let token = link.brille_web_schluessel(false).unwrap();
        let relay = Relay::mit_rohr("http://127.0.0.1:9", &rohr, link.clone());
        tokio::spawn(relay.clone().run_brille(Arc::new(Host)));
        let b = Brille::neu(&rohr, &token, "brille1");
        let send = |req: Value| b.send(req);
        let now = chrono::Utc::now().timestamp();
        let ulaw = base64::engine::general_purpose::STANDARD.encode(vec![0xffu8; 2000]);
        // 1. Jemand redet, aber nicht mit Nova: keine Antwort. 2. „Hey Nova“: Nova horcht auf.
        send(json!({"id": "w1", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        send(json!({"id": "w2", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        // 3. Gleich danach die Frage ohne „Hey Nova“, noch bevor die Brille das „Ja?“ hat (darum ohne „folge“):
        //    verstanden, beantwortet, mit Ton
        tokio::time::sleep(Duration::from_millis(60)).await;
        send(json!({"id": "w3", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["id"].as_str()), (Some("ja"), Some("w2")));
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["text"].as_str()), (Some("gehoert"), Some("Wie spät ist es?")));
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["antwort"].as_str()), (Some("antwort"), Some("ECHO Wie spät ist es?")));
        assert_eq!((m["ton"].as_str(), m["ton_art"].as_str()), (Some("/w=="), Some("ulaw16")));
        // 4. Danach redet er mit jemand anderem: Das „Ja?“ ist verbraucht, Nova bleibt still
        send(json!({"id": "w3b", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        // 5. „Was siehst du?“: Die Brille soll ein Foto machen
        send(json!({"id": "w4", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        assert_eq!(b.next().await["typ"], "gehoert");
        let m = b.next().await;
        assert_eq!((m["typ"].as_str(), m["text"].as_str()), (Some("foto"), Some("was siehst du?")));
        // 6. Mit Foto: ohne Schlüssel für eine sehende KI kommt ein klarer Fehler zurück
        send(json!({"id": "w5", "zeit": now, "art": "frage", "text": "was siehst du?", "bild": "AAAA", "ton": true})).await;
        assert_eq!(b.next().await["typ"], "angekommen");
        let m = b.next().await;
        assert_eq!(m["typ"], "fehler");
        assert!(m["fehler"].as_str().unwrap().contains("Schlüssel"), "{m}");
        *crate::link::tests::BRILLE_TEST_TEXTE.lock().unwrap() = None;
        *crate::link::tests::BRILLE_TEST_TON.lock().unwrap() = None;
    }

    /// Für den Browser-Test der Web-App: `NOVA_BRILLE_ROHR=http://127.0.0.1:8097 NOVA_BRILLE_DATA=/tmp/x cargo test -p nova-core brille_live -- --ignored`
    /// (ein echter Piping Server: `npx piping-server --http-port 8097`; oder gleich `https://ppng.io`).
    /// Läuft 90 s (oder $NOVA_BRILLE_SEKUNDEN), antwortet mit „ECHO …“ und schreibt den Brillen-Link nach $NOVA_BRILLE_DATA/link.txt.
    #[tokio::test]
    #[ignore]
    async fn brille_live() {
        use crate::db::Db;
        use crate::handy::Device;
        use crate::memory::Memory;
        use crate::settings::Settings;
        use async_trait::async_trait;
        use std::sync::RwLock;
        struct Host;
        #[async_trait]
        impl LinkHost for Host {
            fn location(&self) -> Device {
                Device::Pc
            }
            fn since(&self) -> i64 {
                0
            }
            async fn switch(&self, _: Device) -> String {
                String::new()
            }
            async fn ask(&self, t: &str) -> String {
                tokio::time::sleep(Duration::from_millis(800)).await;
                // Für Vorschaubilder: feste Antwort statt Echo
                std::env::var("NOVA_BRILLE_ANTWORT").unwrap_or_else(|_| format!("ECHO {}", t.lines().last().unwrap_or("")))
            }
            fn tool_definitions(&self) -> Vec<Value> {
                vec![]
            }
            async fn tool(&self, _: &str, _: &Value) -> (String, bool) {
                (String::new(), false)
            }
            fn calendar(&self, _: i64) -> Value {
                json!([])
            }
        }
        // Warnungen auf die Konsole (nur in diesem Test)
        struct Laut;
        impl log::Log for Laut {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, r: &log::Record) {
                if r.level() <= log::Level::Info && r.target().starts_with("nova") {
                    eprintln!("[{}] {}", chrono::Utc::now().format("%H:%M:%S%.3f"), r.args());
                }
            }
            fn flush(&self) {}
        }
        let _ = log::set_logger(&Laut).map(|_| log::set_max_level(log::LevelFilter::Info));
        let (Ok(rohr), Ok(dir)) = (
            std::env::var("NOVA_BRILLE_ROHR"),
            std::env::var("NOVA_BRILLE_DATA"),
        ) else {
            return;
        };
        // Was die „Spracherkennung“ der Reihe nach versteht (mit | getrennt) und welcher Ton zurückkommt (WAV-Datei)
        if let Ok(t) = std::env::var("NOVA_BRILLE_TEXTE") {
            *crate::link::tests::BRILLE_TEST_TEXTE.lock().unwrap() = Some(t.split('|').map(String::from).collect());
        }
        if let Ok(datei) = std::env::var("NOVA_BRILLE_TON") {
            use base64::Engine;
            let ulaw = crate::brille::ulaw_from_wav(&std::fs::read(datei).unwrap()).unwrap();
            *crate::link::tests::BRILLE_TEST_TON.lock().unwrap() = Some((base64::engine::general_purpose::STANDARD.encode(ulaw), "ulaw16".into()));
        }
        let dir = std::path::PathBuf::from(dir);
        let link = Arc::new(Link::new(
            Arc::new(RwLock::new(Settings::default())),
            dir.join("s.json"),
            Memory::new(Db::in_memory().unwrap()),
        ));
        std::fs::write(dir.join("link.txt"), link.brille_web_link(false).unwrap()).unwrap();
        // Der direkte Weg zum Anfassen: $NOVA_BRILLE_GOOGLE = Schlüssel, den die Brille bekommt
        if let Ok(key) = std::env::var("NOVA_BRILLE_GOOGLE") {
            link.settings.write().unwrap().frei_google_key = key;
            let _ = link.memory.remember("Er trinkt seinen Kaffee schwarz.", "über ihn");
        }
        let relay = Relay::mit_rohr("http://127.0.0.1:9", &rohr, link.clone());
        // Discord zum Anfassen: $NOVA_BRILLE_DISCORD = nach so vielen Sekunden schreibt dort jemand etwas Neues
        if let Some(nach) = std::env::var("NOVA_BRILLE_DISCORD").ok().and_then(|s| s.parse::<u64>().ok()) {
            use crate::brille_discord::tests::Falsch;
            link.settings.write().unwrap().discord_bot_token = "bot".into();
            let d = Arc::new(Falsch::default());
            d.schreibe(100, "Lena", "Hat jemand den Clip von gestern?", false);
            d.schreibe(101, "Max", "Ja, liegt im Kanal clips", false);
            d.schreibe(102, "Lena", "Danke dir <@77>!", false);
            if std::env::var("NOVA_BRILLE_DISCORD_VIEL").is_ok() {
                for i in 0..6u64 {
                    d.schreibe(92 + i, "Tom", "Das ist eine längere Nachricht, damit die Liste nicht mehr auf einmal ins Display der Brille passt.", false);
                }
            }
            d.schreibe_in("13", 90, "Max", "Der Sprung über die Brücke, 40 Sekunden", false);
            d.schreibe_in("13", 91, "Tom", "Stark. Den schneide ich heute Abend.", false);
            relay.set_discord(d.clone());
            let (wache, schreiber) = (relay.clone(), d.clone());
            tokio::spawn(async move {
                let mut stand = DiscordStand::default();
                loop {
                    let pause = wache.discord_runde(&mut stand).await;
                    tokio::time::sleep(pause.min(Duration::from_secs(2))).await;
                }
            });
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(nach)).await;
                schreiber.schreibe(103, "Max", "Kommst du heute Abend zum Zocken? Wir starten um neun.", false);
                eprintln!("Discord: Max hat geschrieben");
            });
        }
        let sekunden = std::env::var("NOVA_BRILLE_SEKUNDEN").ok().and_then(|s| s.parse().ok()).unwrap_or(90);
        let _ =
            tokio::time::timeout(Duration::from_secs(sekunden), relay.run_brille(Arc::new(Host))).await;
    }

    /// Feste Werte für den Test der Brillen-Web-App (`brille-web/test.mjs`).
    #[test]
    fn brille_same_as_web() {
        let k = brille_keys("0123456789abcdef");
        assert_eq!(k.pc_topic, KNOWN_BRILLE_PC_TOPIC);
        assert_eq!(k.handy_topic, KNOWN_BRILLE_ANTWORT_TOPIC);
        assert_eq!(hex(&k.key), KNOWN_BRILLE_KEY);
        // Fest versiegelt bzw. von der Web-App (krypto.js) versiegelt
        assert_eq!(
            open(&k.key, "AAECAwQFBgcICQoLFy8gyv7ryANMV5ztKWo0ahCHNzs=").unwrap(),
            b"Nova"
        );
        assert_eq!(
            open(&k.key, "25WenHReKeNp7b6ksCAt+reVbvAL6aok8iQPurNQYS8=").unwrap(),
            b"Nova"
        );
    }

    const KNOWN_BRILLE_PC_TOPIC: &str = "novab8f81187bf69dc605f19714f9";
    const KNOWN_BRILLE_ANTWORT_TOPIC: &str = "novab74b063c0fb08120c1b465b37";
    const KNOWN_BRILLE_KEY: &str =
        "62fec3caf22635bce8ece1118337ddbe6a82b8ab7d831269d982a6d6a2fad8a3";
    const KNOWN_PC_TOPIC: &str = "nova9f265837a048598bf40cfc6f";
    const KNOWN_SEALED: &str = "AAECAwQFBgcICQoLXK5lz/XhU4X8BPsYEjlc6C2Xz1U=";
}
