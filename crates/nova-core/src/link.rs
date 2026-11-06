//! Verbindung zur Nova-App auf dem Handy (nur im Heimnetz).
//!
//! Nova lebt immer auf genau einem Gerät. Die Handy-App fragt den PC alle paar Sekunden, wo Nova gerade wohnt,
//! und zieht auf „Nova switch Handy“ hin zu sich bzw. meldet „Nova switch PC“ hierher. Außerdem kann Nova vom
//! Handy aus Aufträge am PC erledigen lassen.
//!
//! Koppeln: Am PC „Handy verbinden“ → sechsstelliger Code (10 Minuten gültig). Die App findet den PC per
//! UDP-Rundruf, schickt den Code und bekommt dafür einen eigenen Schlüssel plus die Einstellungen (API-Schlüssel,
//! Stimme, MAC-Adresse für Wake-on-LAN), damit man am Handy nichts abtippen muss.

use crate::handy::Device;
use crate::memory::Memory;
use crate::settings::Settings;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const PORT: u16 = 7341;
const DISCOVER: &[u8] = b"NOVA_SUCHE";
const CODE_TTL: Duration = Duration::from_secs(600);
const MAX_TRIES: u32 = 5;
const MAX_BODY: usize = 256 * 1024;
/// So lange gilt die App als erreichbar, nachdem sie sich zuletzt gemeldet hat.
const ALIVE: Duration = Duration::from_secs(30);
const PHONE_LOG_KEY: &str = "_handy_verlauf";

/// Was der PC für die Verbindung tun muss (implementiert die Tauri-App).
#[async_trait]
pub trait LinkHost: Send + Sync {
    fn location(&self) -> Device;
    /// Seit wann Nova dort lebt (Unix-Millisekunden)
    fn since(&self) -> i64;
    /// Zieht Nova um („pc“ zeigt ihn wieder in der Ecke, „handy“ versteckt ihn).
    async fn switch(&self, to: Device) -> String;
    /// Ein Auftrag vom Handy (z. B. „mach Spotify an“). Gibt Novas Antwort zurück.
    async fn ask(&self, text: &str) -> String;
}

struct Pairing {
    code: String,
    created: Instant,
    tries: u32,
}

pub struct Link {
    pub settings: Arc<RwLock<Settings>>,
    pub settings_path: std::path::PathBuf,
    pub memory: Memory,
    pairing: Mutex<Option<Pairing>>,
    last_seen: Mutex<Option<Instant>>,
    /// Erinnerungen und Gedanken vom PC, die die App beim nächsten Melden abholt und vorliest
    notices: Mutex<Vec<String>>,
    /// Eigene IP-Adresse der letzten Verbindung vom Handy (zeigt, welche Netzwerkkarte zählt)
    local_ip: Mutex<Option<std::net::IpAddr>>,
}

pub struct Response {
    pub status: u16,
    pub body: Value,
}

fn ok(body: Value) -> Response {
    Response { status: 200, body }
}

fn fail(status: u16, msg: &str) -> Response {
    Response { status, body: json!({"fehler": msg}) }
}

fn random_digits(n: usize) -> String {
    let mut buf = vec![0u8; n];
    getrandom::getrandom(&mut buf).expect("Zufall");
    buf.iter().map(|b| char::from(b'0' + b % 10)).collect()
}

fn random_token() -> String {
    let mut buf = [0u8; 24];
    getrandom::getrandom(&mut buf).expect("Zufall");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Vergleich in konstanter Zeit, damit man den Schlüssel nicht Zeichen für Zeichen erraten kann.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// MAC-Adresse und Broadcast-Adresse der Netzwerkkarte, über die das Handy den PC erreicht (für Wake-on-LAN).
/// `local` = die eigene IP-Adresse dieser Verbindung; ohne sie die Standard-Netzwerkkarte.
pub fn wake_info(local: Option<std::net::IpAddr>) -> (String, String) {
    let pick = |i: &netdev::Interface| {
        let mac = i.mac_addr.map(|m| m.to_string()).unwrap_or_default();
        let bcast = i
            .ipv4
            .first()
            .map(|n| {
                let ip = u32::from(n.addr());
                let mask = u32::from(n.netmask());
                std::net::Ipv4Addr::from(ip | !mask).to_string()
            })
            .unwrap_or_else(|| "255.255.255.255".into());
        (mac, bcast)
    };
    if let Some(std::net::IpAddr::V4(ip)) = local {
        if let Some(i) = netdev::get_interfaces().iter().find(|i| i.ipv4.iter().any(|n| n.addr() == ip)) {
            return pick(i);
        }
    }
    match netdev::get_default_interface() {
        Ok(i) => pick(&i),
        Err(_) => (String::new(), "255.255.255.255".into()),
    }
}

fn pc_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "PC".into())
}

impl Link {
    pub fn new(settings: Arc<RwLock<Settings>>, settings_path: std::path::PathBuf, memory: Memory) -> Self {
        Self { settings, settings_path, memory, pairing: Mutex::new(None), last_seen: Mutex::new(None), notices: Mutex::new(vec![]), local_ip: Mutex::new(None) }
    }

    fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn paired(&self) -> bool {
        !self.settings().handy_token.is_empty()
    }

    /// Hat sich die App in den letzten Sekunden gemeldet?
    pub fn phone_alive(&self) -> bool {
        self.last_seen.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < ALIVE)
    }

    pub fn push_notice(&self, text: &str) {
        let mut n = self.notices.lock().unwrap_or_else(|e| e.into_inner());
        n.push(text.to_string());
        let len = n.len();
        if len > 10 {
            n.drain(..len - 10);
        }
    }

    /// Neuer Kopplungscode (ersetzt einen alten).
    pub fn start_pairing(&self) -> String {
        let code = random_digits(6);
        *self.pairing.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Pairing { code: code.clone(), created: Instant::now(), tries: 0 });
        code
    }

    /// Was Nova am Handy zuletzt besprochen hat (kommt beim „switch PC“ mit), solange es frisch ist.
    pub fn phone_context(&self) -> Option<String> {
        let raw = self.memory.get_profile(PHONE_LOG_KEY)?;
        let v: Value = serde_json::from_str(&raw).ok()?;
        let at = v["zeit"].as_i64()?;
        if chrono::Utc::now().timestamp() - at > 30 * 60 {
            return None;
        }
        let text = v["text"].as_str()?.to_string();
        (!text.is_empty()).then_some(text)
    }

    fn authorized(&self, auth: Option<&str>) -> bool {
        let token = self.settings().handy_token;
        let given = auth.unwrap_or("").trim_start_matches("Bearer ").trim();
        !token.is_empty() && same(given, &token)
    }

    fn pair(&self, body: &Value) -> Response {
        let code = body["code"].as_str().unwrap_or("").trim().to_string();
        {
            let mut guard = self.pairing.lock().unwrap_or_else(|e| e.into_inner());
            let Some(p) = guard.as_mut() else {
                return fail(403, "Kein Kopplungscode aktiv. Sag am PC: „Nova, verbinde mein Handy“.");
            };
            if p.created.elapsed() > CODE_TTL {
                *guard = None;
                return fail(403, "Der Code ist abgelaufen. Lass dir am PC einen neuen geben.");
            }
            if !same(&code, &p.code) {
                p.tries += 1;
                if p.tries >= MAX_TRIES {
                    *guard = None;
                    return fail(403, "Zu viele falsche Versuche. Lass dir am PC einen neuen Code geben.");
                }
                return fail(403, "Falscher Code.");
            }
            *guard = None;
        }
        let mut s = self.settings();
        s.handy_token = random_token();
        if let Err(e) = s.save(&self.settings_path) {
            return fail(500, &format!("Konnte nicht speichern: {e}"));
        }
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s.clone();
        *self.last_seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        let (mac, broadcast) = wake_info(*self.local_ip.lock().unwrap_or_else(|e| e.into_inner()));
        ok(json!({
            "token": s.handy_token,
            "pc": pc_name(),
            "name": s.user_name,
            "anthropic_api_key": s.anthropic_api_key,
            "model": s.model,
            "elevenlabs_api_key": s.elevenlabs_api_key,
            "elevenlabs_voice_id": s.elevenlabs_voice_id,
            "elevenlabs_model": s.elevenlabs_model,
            "stt_model": s.stt_model,
            "language": s.language,
            "wake_word": s.wake_word,
            "mac": mac,
            "broadcast": broadcast,
        }))
    }

    fn context(&self) -> Response {
        let recent: Vec<Value> = self
            .memory
            .recent_log(20)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .map(|l| json!({"rolle": l.role, "text": l.text.chars().take(400).collect::<String>(), "zeit": l.ts}))
            .collect();
        ok(json!({
            "wissen": self.memory.summary_for_prompt(),
            "fokus": self.memory.get_profile("aktueller_fokus"),
            "verlauf": recent,
        }))
    }

    /// Das Handy-Gespräch kommt mit an den PC: ins Gesprächsprotokoll und als frischer Kontext.
    fn store_phone_log(&self, verlauf: &Value) {
        let name = self.settings().user_name;
        let mut lines = vec![];
        for turn in verlauf.as_array().cloned().unwrap_or_default().iter().take(40) {
            let rolle = turn["rolle"].as_str().unwrap_or("");
            let text: String = turn["text"].as_str().unwrap_or("").chars().take(600).collect();
            if text.trim().is_empty() {
                continue;
            }
            let role = if rolle == "nova" { "Nova (Handy)".to_string() } else { format!("{name} (Handy)") };
            let _ = self.memory.log(&role, &text);
            lines.push(format!("{role}: {text}"));
        }
        if !lines.is_empty() {
            let v = json!({"zeit": chrono::Utc::now().timestamp(), "text": lines.join("\n")});
            let _ = self.memory.set_profile(PHONE_LOG_KEY, &v.to_string());
        }
    }

    /// Bearbeitet eine Anfrage der App.
    pub async fn handle(&self, host: &dyn LinkHost, method: &str, path: &str, auth: Option<&str>, body: &Value) -> Response {
        if method == "POST" && path == "/koppeln" {
            return self.pair(body);
        }
        if method == "GET" && path == "/hallo" {
            return ok(json!({"nova": "pc", "pc": pc_name(), "gekoppelt": self.paired()}));
        }
        if !self.authorized(auth) {
            return fail(401, "Nicht gekoppelt. Verbinde das Handy neu.");
        }
        *self.last_seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        let ort = |d: Device| if d == Device::Handy { "handy" } else { "pc" };
        match (method, path) {
            ("GET", "/status") => {
                let notices: Vec<String> = if host.location() == Device::Handy {
                    std::mem::take(&mut *self.notices.lock().unwrap_or_else(|e| e.into_inner()))
                } else {
                    vec![]
                };
                let (mac, broadcast) = wake_info(*self.local_ip.lock().unwrap_or_else(|e| e.into_inner()));
                ok(json!({
                    "ort": ort(host.location()), "seit": host.since(), "pc": pc_name(), "nachrichten": notices,
                    "mac": mac, "broadcast": broadcast,
                }))
            }
            ("GET", "/kontext") => self.context(),
            ("POST", "/wechsel") => {
                let to = match body["ort"].as_str() {
                    Some("pc") => Device::Pc,
                    Some("handy") => Device::Handy,
                    _ => return fail(400, "ort muss pc oder handy sein"),
                };
                if to == Device::Pc {
                    self.store_phone_log(&body["verlauf"]);
                }
                let said = host.switch(to).await;
                ok(json!({"ort": ort(host.location()), "antwort": said}))
            }
            ("POST", "/auftrag") => {
                let text = body["text"].as_str().unwrap_or("").trim();
                if text.is_empty() {
                    return fail(400, "text fehlt");
                }
                let name = self.settings().user_name;
                let framed = format!(
                    "[Auftrag von {name} über die Nova-App auf seinem Handy. Er sieht den PC gerade nicht; erledige \
                     es und antworte in einem kurzen Satz, was du getan hast.]\n{text}"
                );
                ok(json!({"antwort": host.ask(&framed).await}))
            }
            _ => fail(404, "Unbekannt"),
        }
    }
}

fn parse_request(raw: &[u8]) -> Option<(String, String, Option<String>, usize, usize)> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let path = first.next()?.split('?').next()?.to_string();
    let mut auth = None;
    let mut len = 0usize;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "authorization" => auth = Some(v.trim().to_string()),
            "content-length" => len = v.trim().parse().ok()?,
            _ => {}
        }
    }
    Some((method, path, auth, end + 4, len))
}

async fn serve_conn(link: Arc<Link>, host: Arc<dyn LinkHost>, mut sock: tokio::net::TcpStream) {
    let mut raw = Vec::with_capacity(2048);
    let mut buf = [0u8; 4096];
    let parsed = loop {
        let n = match tokio::time::timeout(Duration::from_secs(10), sock.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => return,
        };
        raw.extend_from_slice(&buf[..n]);
        if raw.len() > MAX_BODY {
            return;
        }
        if let Some(p) = parse_request(&raw) {
            if raw.len() >= p.3 + p.4 {
                break p;
            }
        }
    };
    let (method, path, auth, start, len) = parsed;
    if let Ok(addr) = sock.local_addr() {
        *link.local_ip.lock().unwrap_or_else(|e| e.into_inner()) = Some(addr.ip());
    }
    let body: Value = serde_json::from_slice(&raw[start..start + len]).unwrap_or(Value::Null);
    let resp = link.handle(host.as_ref(), &method, &path, auth.as_deref(), &body).await;
    let text = resp.body.to_string();
    let reason = match resp.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let out = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        resp.status,
        text.len()
    );
    let _ = sock.write_all(out.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// Startet den kleinen Server (TCP) und die Antwort auf den Suchruf der App (UDP), beide auf Port 7341.
pub async fn serve(link: Arc<Link>, host: Arc<dyn LinkHost>) -> std::io::Result<()> {
    let udp = tokio::net::UdpSocket::bind(("0.0.0.0", PORT)).await?;
    tokio::spawn(async move {
        let mut buf = [0u8; 64];
        loop {
            if let Ok((n, from)) = udp.recv_from(&mut buf).await {
                if &buf[..n] == DISCOVER {
                    let answer = json!({"nova": "pc", "port": PORT, "pc": pc_name()}).to_string();
                    let _ = udp.send_to(answer.as_bytes(), from).await;
                }
            }
        }
    });
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", PORT)).await?;
    loop {
        let (sock, _) = listener.accept().await?;
        tokio::spawn(serve_conn(link.clone(), host.clone(), sock));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Host {
        handy: AtomicBool,
        asked: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl LinkHost for Host {
        fn location(&self) -> Device {
            if self.handy.load(Ordering::SeqCst) {
                Device::Handy
            } else {
                Device::Pc
            }
        }
        fn since(&self) -> i64 {
            0
        }
        async fn switch(&self, to: Device) -> String {
            self.handy.store(to == Device::Handy, Ordering::SeqCst);
            "ok".into()
        }
        async fn ask(&self, text: &str) -> String {
            self.asked.lock().unwrap().push(text.into());
            "Erledigt.".into()
        }
    }

    fn setup() -> (Link, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { anthropic_api_key: "sk-test".into(), ..Default::default() };
        let link = Link::new(Arc::new(RwLock::new(s)), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap()));
        (link, dir)
    }

    #[tokio::test]
    async fn pairing_then_switching() {
        let (link, _dir) = setup();
        let host = Host::default();
        let r = link.handle(&host, "GET", "/status", None, &Value::Null).await;
        assert_eq!(r.status, 401);
        let r = link.handle(&host, "POST", "/koppeln", None, &json!({"code": "123"})).await;
        assert_eq!(r.status, 403);

        let code = link.start_pairing();
        assert_eq!(code.len(), 6);
        let r = link.handle(&host, "POST", "/koppeln", None, &json!({"code": code})).await;
        assert_eq!(r.status, 200);
        assert_eq!(r.body["anthropic_api_key"], "sk-test");
        let token = r.body["token"].as_str().unwrap().to_string();
        assert!(link.paired() && link.phone_alive());
        // Code gilt nur einmal
        let r = link.handle(&host, "POST", "/koppeln", None, &json!({"code": code})).await;
        assert_eq!(r.status, 403);

        let auth = format!("Bearer {token}");
        let r = link.handle(&host, "POST", "/wechsel", Some(&auth), &json!({"ort": "handy"})).await;
        assert_eq!(r.body["ort"], "handy");
        link.push_notice("Trink was.");
        let r = link.handle(&host, "GET", "/status", Some(&auth), &Value::Null).await;
        assert_eq!(r.body["nachrichten"][0], "Trink was.");
        let r = link.handle(&host, "GET", "/status", Some(&auth), &Value::Null).await;
        assert!(r.body["nachrichten"].as_array().unwrap().is_empty());
        let r = link
            .handle(
                &host,
                "POST",
                "/wechsel",
                Some(&auth),
                &json!({"ort": "pc", "verlauf": [{"rolle": "varo", "text": "Wie wird das Wetter?"}, {"rolle": "nova", "text": "Sonnig."}]}),
            )
            .await;
        assert_eq!(r.body["ort"], "pc");
        assert!(link.phone_context().unwrap().contains("Sonnig."));
        let r = link.handle(&host, "GET", "/kontext", Some(&auth), &Value::Null).await;
        assert_eq!(r.body["verlauf"].as_array().unwrap().len(), 2);

        let r = link.handle(&host, "POST", "/auftrag", Some(&auth), &json!({"text": "mach Spotify an"})).await;
        assert_eq!(r.body["antwort"], "Erledigt.");
        assert!(host.asked.lock().unwrap()[0].contains("mach Spotify an"));

        let r = link.handle(&host, "GET", "/status", Some("Bearer falsch"), &Value::Null).await;
        assert_eq!(r.status, 401);
    }

    #[tokio::test]
    async fn too_many_wrong_codes() {
        let (link, _dir) = setup();
        let host = Host::default();
        let code = link.start_pairing();
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..MAX_TRIES {
            link.handle(&host, "POST", "/koppeln", None, &json!({"code": wrong})).await;
        }
        let r = link.handle(&host, "POST", "/koppeln", None, &json!({"code": code})).await;
        assert_eq!(r.status, 403);
    }

    /// Echter Netzwerk-Test: Suchruf per UDP, dann Koppeln und Status über HTTP – wie die App es macht.
    #[tokio::test]
    async fn real_sockets() {
        let (link, _dir) = setup();
        let link = Arc::new(link);
        let code = link.start_pairing();
        tokio::spawn(serve(link.clone(), Arc::new(Host::default())));
        tokio::time::sleep(Duration::from_millis(200)).await;

        let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        udp.send_to(DISCOVER, ("127.0.0.1", PORT)).await.unwrap();
        let mut buf = [0u8; 256];
        let (n, _) = tokio::time::timeout(Duration::from_secs(2), udp.recv_from(&mut buf)).await.unwrap().unwrap();
        let answer: Value = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(answer["port"], PORT);

        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{PORT}");
        let r: Value = client.post(format!("{base}/koppeln")).json(&json!({"code": code})).send().await.unwrap().json().await.unwrap();
        let token = r["token"].as_str().unwrap();
        let resp = client.get(format!("{base}/status")).bearer_auth(token).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let st: Value = resp.json().await.unwrap();
        assert_eq!(st["ort"], "pc");
        let resp = client.get(format!("{base}/status")).send().await.unwrap();
        assert_eq!(resp.status(), 401);
    }

    #[test]
    fn parses_http() {
        let raw = b"POST /wechsel?x=1 HTTP/1.1\r\nAuthorization: Bearer abc\r\nContent-Length: 2\r\n\r\n{}";
        let (m, p, a, start, len) = parse_request(raw).unwrap();
        assert_eq!((m.as_str(), p.as_str(), a.as_deref(), len), ("POST", "/wechsel", Some("Bearer abc"), 2));
        assert_eq!(&raw[start..start + len], b"{}");
    }
}
