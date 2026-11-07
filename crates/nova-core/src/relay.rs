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
}

impl Relay {
    pub fn new(base: &str, link: Arc<Link>) -> Arc<Self> {
        Arc::new(Self {
            base: base.trim_end_matches('/').to_string(),
            client: reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).build().expect("HTTP-Client"),
            link,
            connected: AtomicBool::new(false),
            seen: Mutex::new(VecDeque::new()),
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

    /// Hört dauerhaft auf den PC-Briefkasten (verbindet sich bei Abbrüchen neu).
    pub async fn run(self: Arc<Self>, host: Arc<dyn LinkHost>) {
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
                let chunk = match tokio::time::timeout(Duration::from_secs(120), resp.chunk()).await {
                    Ok(Ok(Some(c))) => c,
                    _ => break,
                };
                buf.extend_from_slice(&chunk);
                while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=pos).collect();
                    let Ok(msg) = serde_json::from_slice::<Value>(&line) else { continue };
                    if msg["event"] != "message" {
                        continue;
                    }
                    if let Some(id) = msg["id"].as_str() {
                        since = id.to_string();
                    }
                    let Some(text) = self.message_text(&msg).await else { continue };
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

    const KNOWN_PC_TOPIC: &str = "nova9f265837a048598bf40cfc6f";
    const KNOWN_SEALED: &str = "AAECAwQFBgcICQoLXK5lz/XhU4X8BPsYEjlc6C2Xz1U=";
}
