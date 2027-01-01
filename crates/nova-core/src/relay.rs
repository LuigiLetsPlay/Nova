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
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_URL: &str = "https://ntfy.sh";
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

/// Briefkästen und Schlüssel der Brillen-Web-App (genauso in `brille-web/nova.js`).
/// `pc_topic` = Fragen von der Brille, `handy_topic` = Antworten an die Brille.
pub fn brille_keys(token: &str) -> Keys {
    let h = |p: &str| Sha256::digest(format!("{p}{token}").as_bytes());
    Keys {
        pc_topic: format!("novab{}", &hex(&h("nova-brille-pc:"))[..24]),
        handy_topic: format!("novab{}", &hex(&h("nova-brille-antwort:"))[..24]),
        key: h("nova-brille-key:").into(),
    }
}

/// Längere Antworten passen nicht ins Brillen-Display (und ntfy macht ab 4 KB einen Anhang daraus).
/// So lange nach Novas „Ja?“ gilt der nächste Satz von der Brille ohne Anrede.
const BRILLE_WACH_MS: i64 = 14_000;
const BRILLE_MAX_ANTWORT: usize = 1500;

#[derive(Clone, Copy, PartialEq)]
enum Kanal {
    Handy,
    Brille,
}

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
    seen: Mutex<VecDeque<String>>,
    /// Novas letzte Antwort an die Brille (für „redet er noch mit mir?“ direkt danach)
    brille_letzte: Mutex<String>,
    /// Gehörte Sätze der Brille der Reihe nach verstehen („Hey Nova“ vor der Bitte, die gleich danach kommt)
    brille_reihe: tokio::sync::Mutex<()>,
    /// Bis wann (ms) der nächste Satz ohne Anrede gilt, weil Nova gerade mit „Ja?“ aufgehorcht hat
    brille_wach_bis: std::sync::atomic::AtomicI64,
}

impl Relay {
    pub fn new(base: &str, link: Arc<Link>) -> Arc<Self> {
        Arc::new(Self {
            base: base.trim_end_matches('/').to_string(),
            client: reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build().expect("HTTP-Client"),
            link,
            connected: AtomicBool::new(false),
            seen: Mutex::new(VecDeque::new()),
            brille_letzte: Mutex::new(String::new()),
            brille_reihe: tokio::sync::Mutex::new(()),
            brille_wach_bis: std::sync::atomic::AtomicI64::new(0),
        })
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
        if seen.iter().any(|s| s == id) {
            return false;
        }
        seen.push_back(id.to_string());
        if seen.len() > 200 {
            seen.pop_front();
        }
        true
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

    /// Schickt etwas verschlüsselt an die Brille.
    async fn send_to_glasses(&self, token: &str, value: &Value) -> Result<(), String> {
        let k = brille_keys(token);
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

    fn brille_token(&self) -> String {
        self.link.brille_web_schluessel(false).unwrap_or_default()
    }

    /// Eine Nachricht der Brillen-Web-App: `{id, zeit, art: "hallo" | "frage", text}`.
    async fn on_glasses(self: &Arc<Self>, host: &Arc<dyn LinkHost>, token: &str, sealed: &str) {
        use crate::wache::{wache, Stufe};
        // Link inzwischen erneuert? Dann gilt der alte Schlüssel nicht mehr.
        if self.brille_token() != token {
            return;
        }
        let key = brille_keys(token).key;
        let Some(plain) = open(&key, sealed) else {
            wache().melden(Stufe::Mittel, "fremde_nachricht", "Brille (ntfy.sh, Absender unbekannt)", "Im geheimen Brillen-Briefkasten lag eine Nachricht mit falschem Schlüssel (ignoriert).");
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
        if !self.first_time(&format!("b:{id}")) {
            wache().melden(
                Stufe::Mittel,
                "wiederholte_anfrage",
                "Brille (ntfy.sh)",
                "Eine mitgeschnittene Brillen-Anfrage wurde nochmal eingeworfen (ignoriert).",
            );
            return;
        }
        let answer = match req["art"].as_str().unwrap_or("frage") {
            "hallo" => {
                // „kann“: was dieser PC versteht. Ohne „weck“ (Nova vor 0.67.4) schaltet die Brille das Zuhören nicht ein.
                json!({"typ": "da", "id": id, "pc": std::env::var("COMPUTERNAME").unwrap_or_default(), "kann": ["weck"]})
            }
            _ => {
                // Freihändig („Hey Nova“): Die Brille schickt jeden gehörten Satz. Der PC entscheidet, ob er gemeint
                // ist, und bleibt sonst still (jede Nachricht kostet vom knappen Briefkasten-Kontingent).
                let weck = req["weck"] == true;
                if !weck {
                    // Sofort Bescheid geben, dass der PC die Frage hat – die Brille zeigt dann „denkt …“
                    let _ = self.send_to_glasses(token, &json!({"typ": "angekommen", "id": id})).await;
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
                                let _ = self.send_to_glasses(token, &json!({"typ": "ja", "id": id})).await;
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
                            let _ = self.send_to_glasses(token, &nicht).await;
                        }
                        return;
                    }
                    let _ = self.send_to_glasses(token, &json!({"typ": "gehoert", "id": id, "text": text})).await;
                }
                let bild = req["bild"].as_str().filter(|b| !b.is_empty());
                // Freihändig „Was siehst du?“: Die Brille soll erst ein Foto machen und damit nochmal fragen
                if weck && bild.is_none() && crate::brille::will_sehen(&text) {
                    let _ = self.send_to_glasses(token, &json!({"typ": "foto", "id": id, "text": text})).await;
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
        if let Err(e) = self.send_to_glasses(token, &answer).await {
            log::warn!("Brille Antwort: {e}");
            // Mit Stimme zu groß für den Briefkasten (oder sein Tageslimit für Anhänge ist voll)?
            // Dann wenigstens den Text schicken, die Brille liest ihn selbst vor.
            if answer.get("ton").is_some() {
                let mut ohne = answer.clone();
                if let Some(o) = ohne.as_object_mut() {
                    o.remove("ton");
                    o.remove("ton_art");
                }
                if let Err(e) = self.send_to_glasses(token, &ohne).await {
                    log::warn!("Brille Antwort ohne Ton: {e}");
                }
            }
        }
    }

    /// Hört dauerhaft auf den PC-Briefkasten des Handys (verbindet sich bei Abbrüchen neu).
    pub async fn run(self: Arc<Self>, host: Arc<dyn LinkHost>) {
        self.listen(host, Kanal::Handy).await
    }

    /// Hört dauerhaft auf den Briefkasten der Brillen-Web-App (Meta Ray-Ban Display).
    pub async fn run_brille(self: Arc<Self>, host: Arc<dyn LinkHost>) {
        self.listen(host, Kanal::Brille).await
    }

    async fn listen(self: Arc<Self>, host: Arc<dyn LinkHost>, kanal: Kanal) {
        let mut since = chrono::Utc::now().timestamp().to_string();
        loop {
            let token = if kanal == Kanal::Handy {
                self.token()
            } else {
                self.brille_token()
            };
            if token.is_empty() {
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
            let k = if kanal == Kanal::Handy {
                keys(&token)
            } else {
                brille_keys(&token)
            };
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
            if kanal == Kanal::Handy {
                self.connected.store(true, Ordering::SeqCst);
            }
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
                    match kanal {
                        Kanal::Handy => {
                            tokio::spawn(
                                async move { me.on_request(&host, &key, &token, &text).await },
                            )
                        }
                        Kanal::Brille => {
                            tokio::spawn(async move { me.on_glasses(&host, &token, &text).await })
                        }
                    };
                }
                // Brillen-Link erneuert: sofort auf den neuen Briefkasten wechseln
                if kanal == Kanal::Brille && self.brille_token() != token {
                    break;
                }
            }
            if kanal == Kanal::Handy {
                self.connected.store(false, Ordering::SeqCst);
            }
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
        let base = fake_ntfy().await;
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
        let relay = Relay::new(&base, link.clone());
        tokio::spawn(relay.clone().run_brille(Arc::new(Host)));
        let k = brille_keys(&token);
        let client = reqwest::Client::new();
        let mut sub = client
            .get(format!("{base}/{}/json", k.handy_topic))
            .send()
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let send = |req: Value| {
            let c = client.clone();
            let (b, t, key) = (base.clone(), k.pc_topic.clone(), k.key);
            async move {
                c.post(format!("{b}/{t}"))
                    .body(seal(&key, req.to_string().as_bytes()))
                    .send()
                    .await
                    .unwrap()
            }
        };
        let now = chrono::Utc::now().timestamp();
        send(json!({"id": "h1", "zeit": now, "art": "hallo"})).await;
        let mut buf = vec![];
        async fn next(sub: &mut reqwest::Response, buf: &mut Vec<u8>, key: &[u8; 32]) -> Value {
            loop {
                if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=pos).collect();
                    let m: Value = serde_json::from_slice(&line).unwrap();
                    if m["event"] == "message" {
                        return serde_json::from_slice::<Value>(
                            &open(key, m["message"].as_str().unwrap()).unwrap(),
                        )
                        .unwrap();
                    }
                    continue;
                }
                let chunk = tokio::time::timeout(Duration::from_secs(5), sub.chunk())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                buf.extend_from_slice(&chunk);
            }
        }
        assert_eq!(next(&mut sub, &mut buf, &k.key).await["typ"], "da");
        send(json!({"id": "f1", "zeit": now, "art": "frage", "text": "Wie spät ist es?"})).await;
        assert_eq!(next(&mut sub, &mut buf, &k.key).await["typ"], "angekommen");
        let a = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!(
            (a["typ"].as_str(), a["id"].as_str()),
            (Some("antwort"), Some("f1"))
        );
        assert_eq!(a["antwort"], "ECHO Wie spät ist es?");
        // Zu alt oder doppelt: keine Antwort. Danach kommt nur die nächste echte Frage durch.
        send(json!({"id": "f1", "zeit": now, "art": "frage", "text": "nochmal"})).await;
        send(json!({"id": "alt", "zeit": now - 600, "art": "frage", "text": "alt"})).await;
        // Mit dem Handy-Schlüssel (oder einem alten Brillen-Link) kommt nichts durch
        client
            .post(format!("{base}/{}", k.pc_topic))
            .body(seal(&keys(&token).key, b"{}"))
            .send()
            .await
            .unwrap();
        send(json!({"id": "f2", "zeit": now, "art": "frage", "text": "zwei"})).await;
        assert_eq!(next(&mut sub, &mut buf, &k.key).await["typ"], "angekommen");
        assert_eq!(
            next(&mut sub, &mut buf, &k.key).await["antwort"],
            "ECHO zwei"
        );
        // Neuer Link: der alte Schlüssel gilt sofort nicht mehr
        let neu = link.brille_web_link(true).unwrap();
        assert_ne!(neu, url);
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
        let base = fake_ntfy().await;
        let dir = tempfile::tempdir().unwrap();
        let link = Arc::new(Link::new(Arc::new(RwLock::new(Settings::default())), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap())));
        let token = link.brille_web_schluessel(false).unwrap();
        let relay = Relay::new(&base, link.clone());
        tokio::spawn(relay.clone().run_brille(Arc::new(Host)));
        let k = brille_keys(&token);
        let client = reqwest::Client::new();
        let mut sub = client.get(format!("{base}/{}/json", k.handy_topic)).send().await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let send = |req: Value| {
            let c = client.clone();
            let (b, t, key) = (base.clone(), k.pc_topic.clone(), k.key);
            async move { c.post(format!("{b}/{t}")).body(seal(&key, req.to_string().as_bytes())).send().await.unwrap() }
        };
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
        let now = chrono::Utc::now().timestamp();
        let ulaw = base64::engine::general_purpose::STANDARD.encode(vec![0xffu8; 2000]);
        let mut buf = vec![];
        // 1. Jemand redet, aber nicht mit Nova: keine Antwort. 2. „Hey Nova“: Nova horcht auf.
        send(json!({"id": "w1", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        send(json!({"id": "w2", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        // 3. Gleich danach die Frage ohne „Hey Nova“, noch bevor die Brille das „Ja?“ hat (darum ohne „folge“):
        //    verstanden, beantwortet, mit Ton
        tokio::time::sleep(Duration::from_millis(60)).await;
        send(json!({"id": "w3", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        let m = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!((m["typ"].as_str(), m["id"].as_str()), (Some("ja"), Some("w2")));
        let m = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!((m["typ"].as_str(), m["text"].as_str()), (Some("gehoert"), Some("Wie spät ist es?")));
        let m = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!((m["typ"].as_str(), m["antwort"].as_str()), (Some("antwort"), Some("ECHO Wie spät ist es?")));
        assert_eq!((m["ton"].as_str(), m["ton_art"].as_str()), (Some("/w=="), Some("ulaw16")));
        // 4. Danach redet er mit jemand anderem: Das „Ja?“ ist verbraucht, Nova bleibt still
        send(json!({"id": "w3b", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        // 5. „Was siehst du?“: Die Brille soll ein Foto machen
        send(json!({"id": "w4", "zeit": now, "art": "frage", "weck": true, "ton": true, "ulaw": ulaw})).await;
        assert_eq!(next(&mut sub, &mut buf, &k.key).await["typ"], "gehoert");
        let m = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!((m["typ"].as_str(), m["text"].as_str()), (Some("foto"), Some("was siehst du?")));
        // 6. Mit Foto: ohne Schlüssel für eine sehende KI kommt ein klarer Fehler zurück
        send(json!({"id": "w5", "zeit": now, "art": "frage", "text": "was siehst du?", "bild": "AAAA", "ton": true})).await;
        assert_eq!(next(&mut sub, &mut buf, &k.key).await["typ"], "angekommen");
        let m = next(&mut sub, &mut buf, &k.key).await;
        assert_eq!(m["typ"], "fehler");
        assert!(m["fehler"].as_str().unwrap().contains("Schlüssel"), "{m}");
        *crate::link::tests::BRILLE_TEST_TEXTE.lock().unwrap() = None;
        *crate::link::tests::BRILLE_TEST_TON.lock().unwrap() = None;
    }

    /// Für den Browser-Test der Web-App: `NOVA_BRILLE_NTFY=http://127.0.0.1:8099 NOVA_BRILLE_DATA=/tmp/x cargo test -p nova-core brille_live -- --ignored`
    /// Läuft 90 s, antwortet mit „ECHO …“ und schreibt den Brillen-Link nach $NOVA_BRILLE_DATA/link.txt.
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
        let (Ok(base), Ok(dir)) = (
            std::env::var("NOVA_BRILLE_NTFY"),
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
        let relay = Relay::new(&base, link);
        let _ =
            tokio::time::timeout(Duration::from_secs(90), relay.run_brille(Arc::new(Host))).await;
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
