//! Verbindung zur Nova-App auf dem Handy (im Heimnetz; unterwegs über `relay`).
//!
//! Sicherheit: Im Heimnetz geht nichts im Klartext über die Leitung. Beim Koppeln tauschen PC und App einen
//! Schlüssel aus (ECDH P-256, dazu der Code vom PC-Bildschirm); danach ist jede Anfrage mit AES-256-GCM
//! verschlüsselt (Route `/sicher`, derselbe Schlüssel wie die Fernverbindung) und enthält Zeit und Kennung gegen
//! Wiederholungen. Der Kopplungs-Schlüssel selbst wird nie mitgeschickt.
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
const MAX_BODY: usize = 4 * 1024 * 1024; // Sprachaufnahmen vom Handy (bis ~20 s)
/// So lange gilt die App als erreichbar, nachdem sie sich zuletzt gemeldet hat.
const ALIVE: Duration = Duration::from_secs(75); // Handy fragt alle 20–30 s nach
const PHONE_LOG_KEY: &str = "_handy_verlauf";
/// So lange zeigt Nova am PC, was gerade auf dem Handy besprochen wurde.
const PHONE_CONTEXT_SECS: i64 = 3 * 60 * 60;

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
    /// Alle Werkzeug-Definitionen am PC (die Verbindung gibt nur die für das Handy freigegebenen weiter).
    fn tool_definitions(&self) -> Vec<Value>;
    /// Führt ein Werkzeug am PC aus: (Ergebnis, ist_fehler).
    async fn tool(&self, name: &str, args: &Value) -> (String, bool);
    /// Termine der nächsten Tage (für die Handy-Kopie des Kalenders).
    fn calendar(&self, days: i64) -> Value;
    /// Handy-Steuerung: Etwas vom Handy ansagen (neue Nachricht, Ergebnis eines Handy-Auftrags).
    fn phone_notice(&self, _text: &str) {}
    /// Ein Handy im WLAN möchte sich koppeln (er soll am PC erlauben oder ablehnen). `pruefzahl` steht
    /// gleichzeitig auf dem Handy – nur wenn beide gleich sind, ist es wirklich sein Handy.
    fn pair_request(&self, _device: &str, _pruefzahl: &str) {}
}

/// Werkzeuge, die Nova auf dem Handy genauso benutzt wie am PC. Sie arbeiten auf demselben Gedächtnis,
/// denselben Listen und demselben Kalender. Ist der PC aus, merkt sich das Handy die Änderungen und reicht sie nach.
pub const PHONE_TOOLS: [&str; 19] = [
    "fakt_merken",
    "fakt_vergessen",
    "gedaechtnis_suchen",
    "fokus_setzen",
    "getrunken",
    "kalender_eintragen",
    "kalender_anzeigen",
    "kalender_suchen",
    "kalender_loeschen",
    "verhalten_anpassen",
    "liste_hinzufuegen",
    "liste_entfernen",
    "liste_anzeigen",
    "andere_ki_fragen",
    "internet_suchen",
    "webseite_lesen",
    "internet_plattform",
    "nachrichten",
    "boerse",
];

struct Pairing {
    code: String,
    created: Instant,
    tries: u32,
}

/// Ein Handy im WLAN möchte sich ohne Code koppeln; er erlaubt es am PC mit einem Klick.
///
/// Ablauf (gegen Mithören und gegen einen Angreifer, der sich dazwischenschaltet):
/// 1. Handy schickt eine *Zusage* `sha256(pubA)`, ohne den Schlüssel selbst zu zeigen.
/// 2. PC antwortet mit seinem Schlüssel `pubB`.
/// 3. Handy zeigt erst jetzt `pubA`; der PC prüft die Zusage.
/// 4. Beide zeigen dieselbe Prüfzahl aus `pubA‖pubB`. Ein Angreifer dazwischen müsste seinen Schlüssel festlegen,
///    bevor er den anderen kennt – er kann die Zahl nicht passend machen. Er vergleicht und klickt „Erlauben“.
/// 5. Die Schlüssel gehen nur verschlüsselt an `pubA` – wer mithört oder die Anfrage-Kennung nachmacht, bekommt nichts.
struct PairRequest {
    id: String,
    device: String,
    created: Instant,
    /// Some(true) = erlaubt, Some(false) = abgelehnt
    answer: Option<bool>,
    commit: String,
    pc_key: p256::SecretKey,
    app_pub: Option<(p256::PublicKey, Vec<u8>)>,
    pruefzahl: String,
    from: Option<std::net::IpAddr>,
}

/// Prüfzahl, die PC und Handy beim Koppeln ohne Code zeigen (genauso in der App, `Relay.kt`).
pub fn pruefzahl(app_pub_der: &[u8], pc_pub_sec1: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::new().chain_update(b"nova-pruefzahl:").chain_update(app_pub_der).chain_update(pc_pub_sec1).finalize();
    format!("{:04}", u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 10_000)
}

/// So lange wartet eine Kopplungs-Anfrage auf sein „Erlauben“.
const REQUEST_TTL: Duration = Duration::from_secs(120);

pub struct Link {
    pub settings: Arc<RwLock<Settings>>,
    pub settings_path: std::path::PathBuf,
    pub memory: Memory,
    pairing: Mutex<Option<Pairing>>,
    request: Mutex<Option<PairRequest>>,
    last_seen: Mutex<Option<Instant>>,
    /// Wann die App zuletzt gemeldet hat „Nova ist jetzt hier auf dem Handy“
    arrived: Mutex<Option<Instant>>,
    /// Erinnerungen und Gedanken vom PC, die die App beim nächsten Melden abholt und vorliest
    notices: Mutex<Vec<String>>,
    /// Eigene IP-Adresse der letzten Verbindung vom Handy (zeigt, welche Netzwerkkarte zählt)
    local_ip: Mutex<Option<std::net::IpAddr>>,
    /// Fernverbindung übers Internet (falls eingerichtet)
    pub relay: std::sync::OnceLock<Arc<crate::relay::Relay>>,
    /// Schon gesehene verschlüsselte Anfragen (gegen Wiederholen)
    seen: Mutex<std::collections::HashMap<String, Instant>>,
}

/// So alt darf eine verschlüsselte Anfrage höchstens sein.
const MAX_AGE_SECS: i64 = 120;

/// Schlüssel für die Kopplungs-Antwort: aus dem ECDH-Geheimnis und dem Code (genauso in der App, `PcLink.kt`).
pub fn pairing_key(shared_x: &[u8], code: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"nova-koppeln:");
    h.update(shared_x);
    h.update(code.as_bytes());
    h.finalize().into()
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

pub(crate) fn random_token() -> String {
    let mut buf = [0u8; 24];
    getrandom::getrandom(&mut buf).expect("Zufall");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Vergleich in konstanter Zeit, damit man den Schlüssel nicht Zeichen für Zeichen erraten kann.
/// Liest oder erzeugt `brille.schluessel` im Datenordner (64 Hex-Zeichen).
pub fn brille_schluessel(data_dir: &std::path::Path) -> std::io::Result<String> {
    let p = data_dir.join("brille.schluessel");
    if let Ok(k) = std::fs::read_to_string(&p) {
        let k = k.trim().to_string();
        if k.len() >= 32 {
            return Ok(k);
        }
    }
    use p256::elliptic_curve::rand_core::{OsRng, RngCore};
    let mut b = [0u8; 32];
    OsRng.fill_bytes(&mut b);
    let k: String = b.iter().map(|x| format!("{x:02x}")).collect();
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(&p, &k)?;
    Ok(k)
}

/// Schlüssel der Brillen-Web-App (Meta Ray-Ban Display), `brille-web.schluessel` im Datenordner.
/// Eigener Schlüssel, damit ein weitergegebener Brillen-Link nichts anderes öffnet (Handy, Finanz-Cockpit).
/// `neu` = alten Schlüssel wegwerfen (alter Link geht sofort nicht mehr).
pub fn brille_web_schluessel(data_dir: &std::path::Path, neu: bool) -> std::io::Result<String> {
    let p = data_dir.join("brille-web.schluessel");
    if !neu {
        if let Ok(k) = std::fs::read_to_string(&p) {
            let k = k.trim().to_string();
            if k.len() >= 32 && k.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Ok(k);
            }
        }
    }
    let k = random_token();
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(&p, &k)?;
    Ok(k)
}

/// Adresse der Brillen-Web-App (GitHub Pages); der Schlüssel steht hinter `#`, das geht nie an einen Server.
pub const BRILLE_WEB_URL: &str = "https://varoroyale187-prog.github.io/nova-brille/";

pub(crate) fn same(a: &str, b: &str) -> bool {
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
        Self { settings, settings_path, memory, pairing: Mutex::new(None), request: Mutex::new(None), last_seen: Mutex::new(None), arrived: Mutex::new(None), notices: Mutex::new(vec![]), local_ip: Mutex::new(None), relay: std::sync::OnceLock::new(), seen: Mutex::new(Default::default()) }
    }

    fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Brillen-Schlüssel (für die Brillen-App auf diesem PC), wird beim ersten Mal angelegt.
    pub fn brille_schluessel(&self) -> std::io::Result<String> {
        let dir = self.settings_path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        brille_schluessel(&dir)
    }

    /// Schlüssel der Brillen-Web-App (Meta Ray-Ban Display); `neu` macht den alten Link ungültig.
    pub fn brille_web_schluessel(&self, neu: bool) -> std::io::Result<String> {
        let dir = self
            .settings_path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        brille_web_schluessel(&dir, neu)
    }

    /// Der Link, den er in der Meta-AI-App als Web-App einträgt.
    pub fn brille_web_link(&self, neu: bool) -> std::io::Result<String> {
        // Eigene Adresse möglich (Einstellung `brille_web_url`, z. B. bei Netlify), sonst GitHub Pages
        let eigene = self.settings().extra_text("brille_web_url");
        let base = if eigene.starts_with("https://") { eigene } else { BRILLE_WEB_URL.to_string() };
        Ok(format!("{}/#k={}", base.trim_end_matches('/'), self.brille_web_schluessel(neu)?))
    }

    /// Eine Frage von der Brille (Brillen-App auf demselben PC, siehe `brille/`). Antwort kurz fürs Display.
    pub async fn brille(&self, host: &dyn LinkHost, auth: Option<&str>, body: &Value) -> Response {
        let Ok(key) = self.brille_schluessel() else {
            return fail(500, "Brillen-Schlüssel nicht lesbar");
        };
        let given = auth.unwrap_or("").trim_start_matches("Bearer ").trim();
        if given.is_empty() || !same(given, &key) {
            return fail(
                401,
                "Falscher Brillen-Schlüssel (in Nova: Einstellungen → Brille → Schlüssel kopieren)",
            );
        }
        match self
            .brille_frage(host, body["text"].as_str().unwrap_or(""))
            .await
        {
            Ok(antwort) => ok(json!({"antwort": antwort})),
            Err(e) => fail(400, &e),
        }
    }

    /// Frage von einer Brille an Nova (MentraOS-Brücke oder Ray-Ban-Display-Web-App). Antwort kurz fürs Display.
    pub async fn brille_frage(&self, host: &dyn LinkHost, text: &str) -> Result<String, String> {
        if crate::wache::wache().is_lockdown() {
            return Err("Sicherheitssperre am PC ist an. Aufheben nur am PC.".into());
        }
        let text = text.trim();
        if text.is_empty() {
            return Err("text fehlt".into());
        }
        let text: String = text.chars().take(2000).collect();
        let name = self.settings().user_name;
        let framed = format!(
            "[{name} spricht über seine Smart-Glasses (Brille). Er sieht den PC vielleicht gerade nicht. Erledige es \
             selbstständig und antworte sehr kurz (höchstens 2 Sätze, ohne Aufzählungen) – das steht im kleinen \
             Brillen-Display und wird vorgelesen.]\n{text}"
        );
        Ok(host.ask(&framed).await)
    }

    /// Gesprochene Frage von der Brille → Text, mit Novas ganzer Spracherkennungs-Kette.
    /// `ulaw` = µ-law 16 kHz (klein, fürs freihändige Zuhören), sonst eine WAV-Datei; beides base64.
    pub async fn brille_hoeren(&self, audio_b64: &str, ulaw: bool) -> Result<String, String> {
        use base64::Engine;
        let roh = base64::engine::general_purpose::STANDARD.decode(audio_b64.trim()).map_err(|_| "Aufnahme kaputt".to_string())?;
        let wav = if ulaw { crate::brille::wav_from_ulaw(&roh) } else { roh };
        if wav.len() < 1000 {
            return Err("Aufnahme zu kurz".into());
        }
        #[cfg(test)]
        if let Some(t) = tests::brille_test_text() {
            return Ok(t);
        }
        let pcm: Vec<i16> = wav.get(44..).unwrap_or(&[]).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let t = crate::voice::transcribe_any(&self.settings(), wav, "audio/wav", Some(pcm)).await.map_err(|e| e.to_string())?;
        Ok(t.trim().to_string())
    }

    /// Freihändig auf der Brille: Ist der gehörte Satz an Nova gerichtet? Some(Bitte) = ja (leer = nur „Hey Nova“),
    /// None = nicht reagieren. `folge` = direkt nach einer Antwort geht es auch ohne „Hey Nova“.
    pub async fn brille_angesprochen(&self, text: &str, folge: bool, letzte_antwort: &str) -> Option<String> {
        crate::angesprochen::hear(&self.settings(), text, folge, letzte_antwort).await
    }

    /// Die Antwort mit Novas Stimme (für die Brille klein verpackt), siehe [`crate::brille::ton`].
    pub async fn brille_ton(&self, text: &str) -> Option<(String, String)> {
        #[cfg(test)]
        if let Some(t) = tests::brille_test_ton() {
            return Some(t);
        }
        crate::brille::ton(&self.settings(), text).await
    }

    /// Foto von der Brillen-Kamera (JPEG, base64) + Frage → kurze Antwort einer freien KI, die sehen kann.
    pub async fn brille_sehen(&self, jpeg_b64: &str, frage: &str) -> Result<String, String> {
        if crate::wache::wache().is_lockdown() {
            return Err("Sicherheitssperre am PC ist an. Aufheben nur am PC.".into());
        }
        let frage = if frage.trim().is_empty() { "Was siehst du?" } else { frage.trim() };
        let frage: String = frage.chars().take(500).collect();
        let s = self.settings();
        let bitte = format!(
            "Das Foto kommt von der Kamera an der Brille von {}, er schaut gerade darauf. Antworte auf Deutsch, sehr kurz \
             (höchstens 2 Sätze, ohne Aufzählungen) – das steht im kleinen Brillen-Display und wird vorgelesen.\n{frage}",
            s.user_name
        );
        crate::freellm::frage_mit_bildern(&s, &bitte, &[jpeg_b64.trim().to_string()]).await
    }

    pub fn paired(&self) -> bool {
        !self.settings().handy_token.is_empty()
    }

    /// Hat sich die App in den letzten Sekunden gemeldet?
    pub fn phone_alive(&self) -> bool {
        self.last_seen.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < ALIVE)
    }

    /// Hat die App seit `t` bestätigt, dass Nova dort angekommen ist (Symbol sichtbar, Mikrofon an)?
    pub fn arrived_since(&self, t: Instant) -> bool {
        self.arrived.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|a| a >= t)
    }

    /// Novas Wohnort hat sich geändert: Handy sofort benachrichtigen (übers Internet, falls nicht im WLAN).
    pub fn location_changed(&self, device: Device, since: i64) {
        if let Some(r) = self.relay.get() {
            let ort = if device == Device::Handy { "handy" } else { "pc" };
            r.push_event(json!({"art": "ort", "ort": ort, "seit": since}));
        }
    }

    /// Ist die Fernverbindung übers Internet aktiv?
    pub fn relay_connected(&self) -> bool {
        self.relay.get().is_some_and(|r| r.connected.load(std::sync::atomic::Ordering::SeqCst))
    }

    pub fn push_notice(&self, text: &str) {
        if !self.phone_alive() {
            if let Some(r) = self.relay.get() {
                r.push_event(json!({"art": "nachricht", "text": text}));
                return;
            }
        }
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

    /// Wartende Kopplungs-Anfrage (Gerätename), falls eine da ist.
    pub fn pending_request(&self) -> Option<String> {
        let g = self.request.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()
            .filter(|r| r.answer.is_none() && r.app_pub.is_some() && r.created.elapsed() < REQUEST_TTL)
            .map(|r| r.device.clone())
    }

    /// Er hat am PC „Erlauben“ oder „Nein“ gesagt.
    pub fn answer_request(&self, allow: bool) -> bool {
        let mut g = self.request.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut().filter(|r| r.created.elapsed() < REQUEST_TTL && r.app_pub.is_some()) {
            Some(r) => {
                r.answer = Some(allow);
                let who = r.from.map(crate::wache::wer).unwrap_or_default();
                let text = format!("Kopplung von „{}“ {} (Prüfzahl {}).", r.device, if allow { "erlaubt" } else { "abgelehnt" }, r.pruefzahl);
                drop(g);
                crate::wache::wache().melden(crate::wache::Stufe::Info, "kopplung_antwort", &who, &text);
                true
            }
            None => false,
        }
    }

    /// Das Handy fragt (immer wieder), ob es sich koppeln darf. Beim ersten Mal fragt der PC ihn.
    fn pair_request(&self, host: &dyn LinkHost, body: &Value, from: Option<std::net::IpAddr>) -> Response {
        use base64::Engine;
        use p256::pkcs8::DecodePublicKey;
        let b64 = base64::engine::general_purpose::STANDARD;
        let id: String = body["id"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect();
        let device: String = body["geraet"].as_str().unwrap_or("Handy").chars().filter(|c| !c.is_control()).take(60).collect();
        let commit = body["zusage"].as_str().unwrap_or("").trim().to_string();
        if id.len() < 8 {
            return fail(400, "Anfrage ohne Kennung");
        }
        if commit.is_empty() {
            return fail(400, "Bitte die neue Nova-App installieren (sicheres Koppeln mit Prüfzahl).");
        }
        let mut g = self.request.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = g.as_mut() {
            if r.id == id && r.commit == commit {
                if r.created.elapsed() > REQUEST_TTL {
                    *g = None;
                    return ok(json!({"status": "abgelaufen"}));
                }
                let pc_pub = p256::EncodedPoint::from(r.pc_key.public_key());
                // Schritt 3: Das Handy zeigt seinen Schlüssel – passt er zur Zusage?
                if r.app_pub.is_none() {
                    if let Some(der) = body["pub"].as_str().and_then(|p| b64.decode(p.trim()).ok()) {
                        use sha2::{Digest, Sha256};
                        let matches = b64.encode(Sha256::digest(&der)) == commit;
                        let Some(key) = matches.then(|| p256::PublicKey::from_public_key_der(&der).ok()).flatten() else {
                            *g = None;
                            drop(g);
                            if let Some(ip) = from {
                                crate::wache::wache().fehlversuch(ip, "kopplung_manipuliert", "Beim Koppeln passte der Schlüssel nicht zur Zusage (jemand hat sich dazwischengeschaltet?).");
                            }
                            return fail(403, "Schlüssel passt nicht zur Zusage.");
                        };
                        r.pruefzahl = pruefzahl(&der, pc_pub.as_bytes());
                        r.app_pub = Some((key, der));
                        let (dev, zahl) = (r.device.clone(), r.pruefzahl.clone());
                        drop(g);
                        let who = from.map(crate::wache::wer).unwrap_or_else(|| "unbekannt".into());
                        crate::wache::wache().melden(
                            crate::wache::Stufe::Info,
                            "kopplung_anfrage",
                            &who,
                            &format!("Gerät „{dev}“ möchte sich koppeln (Prüfzahl {zahl})."),
                        );
                        host.pair_request(&dev, &zahl);
                        return ok(json!({"status": "wartet", "pub": b64.encode(pc_pub.as_bytes())}));
                    }
                    return ok(json!({"status": "wartet", "pub": b64.encode(pc_pub.as_bytes())}));
                }
                return match r.answer {
                    None => ok(json!({"status": "wartet", "pub": b64.encode(pc_pub.as_bytes())})),
                    Some(false) => {
                        *g = None;
                        ok(json!({"status": "abgelehnt"}))
                    }
                    Some(true) => {
                        let (app_pub, _) = r.app_pub.clone().expect("oben geprüft");
                        let shared = p256::ecdh::diffie_hellman(r.pc_key.to_nonzero_scalar(), app_pub.as_affine());
                        let key = pairing_key(shared.raw_secret_bytes(), "ohne-code");
                        let device = r.device.clone();
                        *g = None;
                        drop(g);
                        match self.pair_payload(&device, from) {
                            Ok(payload) => ok(json!({"status": "ok", "zu": crate::relay::seal(&key, payload.to_string().as_bytes())})),
                            Err(e) => e,
                        }
                    }
                };
            }
            if r.created.elapsed() < REQUEST_TTL {
                return fail(429, "Es wartet schon eine andere Kopplungs-Anfrage.");
            }
        }
        let pc_key = p256::SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let pc_pub = p256::EncodedPoint::from(pc_key.public_key());
        *g = Some(PairRequest {
            id,
            device,
            created: Instant::now(),
            answer: None,
            commit,
            pc_key,
            app_pub: None,
            pruefzahl: String::new(),
            from,
        });
        ok(json!({"status": "wartet", "pub": b64.encode(pc_pub.as_bytes())}))
    }

    /// Was Nova am Handy zuletzt besprochen hat (kommt beim „switch PC“ mit), solange es frisch ist.
    pub fn phone_context(&self) -> Option<String> {
        let raw = self.memory.get_profile(PHONE_LOG_KEY)?;
        let v: Value = serde_json::from_str(&raw).ok()?;
        let at = v["zeit"].as_i64()?;
        if chrono::Utc::now().timestamp() - at > PHONE_CONTEXT_SECS {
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

    fn pair(&self, body: &Value, from: Option<std::net::IpAddr>) -> Response {
        let code = body["code"].as_str().unwrap_or("").trim().to_string();
        // Öffentlicher Schlüssel der App (für den Schlüsseltausch). Alte Apps schicken keinen.
        use base64::Engine;
        use p256::pkcs8::DecodePublicKey;
        let b64 = base64::engine::general_purpose::STANDARD;
        let Some(app_pub) = body["pub"]
            .as_str()
            .and_then(|p| b64.decode(p.trim()).ok())
            .and_then(|der| p256::PublicKey::from_public_key_der(&der).ok())
        else {
            return fail(400, "Bitte die neue Nova-App (ab 0.9.1) installieren.");
        };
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
                if let Some(ip) = from {
                    crate::wache::wache().fehlversuch(ip, "falscher_code", "Falscher Kopplungscode (jemand rät?).");
                }
                if p.tries >= MAX_TRIES {
                    *guard = None;
                    return fail(403, "Zu viele falsche Versuche. Lass dir am PC einen neuen Code geben.");
                }
                return fail(403, "Falscher Code.");
            }
            *guard = None;
        }
        let payload = match self.pair_payload("Handy (mit Code)", from) {
            Ok(p) => p,
            Err(e) => return e,
        };
        // Schlüsseltausch: Nur PC und App kennen das gemeinsame Geheimnis; wer mithört, sieht nichts davon.
        let mine = p256::ecdh::EphemeralSecret::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let shared = mine.diffie_hellman(&app_pub);
        let key = pairing_key(shared.raw_secret_bytes(), &code);
        let my_pub = p256::EncodedPoint::from(mine.public_key());
        ok(json!({
            "pub": b64.encode(my_pub.as_bytes()),
            "zu": crate::relay::seal(&key, payload.to_string().as_bytes()),
        }))
    }

    /// Neuer Handy-Schlüssel (der alte gilt ab jetzt nicht mehr) und alles, was die App zum Start braucht.
    fn pair_payload(&self, device: &str, from: Option<std::net::IpAddr>) -> Result<Value, Response> {
        let mut s = self.settings();
        s.handy_token = random_token();
        if let Err(e) = s.save(&self.settings_path) {
            return Err(fail(500, &format!("Konnte nicht speichern: {e}")));
        }
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s.clone();
        *self.last_seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        // Ein neues Gerät hat jetzt vollen Zugriff: das muss er immer erfahren (falls er es nicht selbst war)
        crate::wache::wache().melden(
            crate::wache::Stufe::Mittel,
            "neues_geraet",
            &from.map(crate::wache::wer).unwrap_or_else(|| "unbekannt".into()),
            &format!("Ein Gerät wurde neu gekoppelt: {device}. Das alte Handy ist damit abgemeldet. Warst du das nicht, sag „Sicherheitssperre“."),
        );
        let (mac, broadcast) = wake_info(*self.local_ip.lock().unwrap_or_else(|e| e.into_inner()));
        Ok(json!({
            "token": s.handy_token,
            "pc": pc_name(),
            "name": s.user_name,
            "anthropic_api_key": s.anthropic_api_key,
            "claude_zugang": s.claude_zugang,
            "frei_google_key": s.frei_google_key,
            "google_stimme": s.google_stimme,
            "frei_groq_key": s.frei_groq_key,
            "frei_openrouter_key": s.frei_openrouter_key,
            "model": s.model,
            "elevenlabs_api_key": s.elevenlabs_api_key,
            "elevenlabs_voice_id": s.elevenlabs_voice_id,
            "elevenlabs_model": s.elevenlabs_model,
            "voice_engine": s.voice_engine,
            "stt_model": s.stt_model,
            "language": s.language,
            "wake_word": s.wake_word,
            "snap_wake": s.snap_wake,
            "mac": mac,
            "broadcast": broadcast,
            "relay_url": s.relay_url,
        }))
    }

    fn first_time(&self, id: &str) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.retain(|_, t| t.elapsed() < Duration::from_secs(MAX_AGE_SECS as u64 * 2));
        seen.insert(id.to_string(), Instant::now()).is_none()
    }

    /// Verschlüsselte Anfrage aus dem Heimnetz: auspacken, prüfen, bearbeiten, Antwort verschlüsselt zurück.
    async fn sealed(&self, host: &dyn LinkHost, body: &Value, from: Option<std::net::IpAddr>) -> Response {
        let token = self.settings().handy_token;
        if token.is_empty() {
            return fail(401, "Nicht gekoppelt. Verbinde das Handy neu.");
        }
        let key = crate::relay::keys(&token).key;
        let Some(req) = body["zu"]
            .as_str()
            .and_then(|z| crate::relay::open(&key, z))
            .and_then(|p| serde_json::from_slice::<Value>(&p).ok())
        else {
            // Jemand ohne den richtigen Schlüssel klopft an (altes Handy nach Neu-Koppeln – oder ein Angreifer)
            if let Some(ip) = from {
                crate::wache::wache().fehlversuch(ip, "falscher_schluessel", "Verschlüsselte Anfrage mit falschem Schlüssel.");
            }
            return fail(401, "Nicht gekoppelt. Verbinde das Handy neu.");
        };
        let id = req["id"].as_str().unwrap_or("");
        let age = chrono::Utc::now().timestamp() - req["zeit"].as_i64().unwrap_or(0);
        if id.is_empty() || age.abs() > MAX_AGE_SECS {
            return fail(401, "Anfrage zu alt oder doppelt (Uhrzeit am Handy prüfen).");
        }
        if !self.first_time(id) {
            // Dieselbe Anfrage nochmal: jemand hat sie mitgeschnitten und spielt sie erneut ab
            if let Some(ip) = from {
                crate::wache::wache().fehlversuch(ip, "wiederholte_anfrage", "Eine mitgeschnittene Anfrage wurde nochmal abgespielt (abgelehnt).");
            }
            return fail(401, "Anfrage zu alt oder doppelt (Uhrzeit am Handy prüfen).");
        }
        let method = req["method"].as_str().unwrap_or("GET").to_string();
        let path = req["path"].as_str().unwrap_or("").to_string();
        if path == "/sicher" || path == "/koppeln" {
            return fail(400, "Ungültig");
        }
        let auth = format!("Bearer {token}");
        let inner = Box::pin(self.handle_from(host, from, &method, &path, Some(&auth), &req["body"])).await;
        let answer = json!({"id": id, "status": inner.status, "body": inner.body});
        ok(json!({"zu": crate::relay::seal(&key, answer.to_string().as_bytes())}))
    }

    fn context(&self, host: &dyn LinkHost) -> Response {
        let recent: Vec<Value> = self
            .memory
            .recent_log(20)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .map(|l| json!({"rolle": l.role, "text": l.text.chars().take(400).collect::<String>(), "zeit": l.ts}))
            .collect();
        let tools: Vec<Value> = host
            .tool_definitions()
            .into_iter()
            .filter(|t| PHONE_TOOLS.contains(&t["name"].as_str().unwrap_or("")))
            .collect();
        let s = self.settings();
        ok(json!({
            "wissen": self.memory.summary_for_prompt(),
            "fokus": self.memory.get_profile("aktueller_fokus"),
            "regeln": crate::tools::selfedit::rules(&self.memory),
            "kalender": host.calendar(30),
            "verlauf": recent,
            "werkzeuge": tools,
            // Damit das Handy selbst verstehen kann, auch wenn der PC aus ist (gleiche Schlüssel wie beim Koppeln)
            "schluessel": {
                // derselbe Claude-Schlüssel wie am PC (sonst nutzt das Handy evtl. einen alten ohne Guthaben)
                "anthropic_api_key": s.anthropic_api_key,
                // "abo" = das Handy nimmt die bezahlte API nur nach seinem Ja
                "claude_zugang": s.claude_zugang,
                "model": s.model,
                "elevenlabs_api_key": s.elevenlabs_api_key,
                "azure_speech_key": s.azure_speech_key,
                // freie KIs direkt vom Handy, wenn der PC aus ist
                "google_stimme": s.google_stimme,
                // gleiche Stimme wie am PC
                "voice_engine": s.voice_engine,
                "elevenlabs_voice_id": s.elevenlabs_voice_id,
                "elevenlabs_model": s.elevenlabs_model,
                "frei_google_key": s.frei_google_key,
                "frei_groq_key": s.frei_groq_key,
                "frei_openrouter_key": s.frei_openrouter_key,
                "azure_speech_region": s.azure_speech_region,
                // damit das Handy in der Tasche der Brille hilft, auch wenn der PC aus ist
                "brille_schluessel": self.brille_web_schluessel(false).unwrap_or_default(),
            },
        }))
    }

    /// Ein Satz aus dem Handy-Gespräch: ins Protokoll und in den frischen Handy-Kontext für Nova am PC.
    fn append_phone_log(&self, rolle: &str, text: &str) {
        let text: String = text.chars().take(600).collect();
        if text.trim().is_empty() {
            return;
        }
        let name = self.settings().user_name;
        let role = if rolle == "nova" { "Nova (Handy)".to_string() } else { format!("{name} (Handy)") };
        let _ = self.memory.log(&role, &text);
        let now = chrono::Utc::now().timestamp();
        let mut lines: Vec<String> = self
            .memory
            .get_profile(PHONE_LOG_KEY)
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .filter(|v| now - v["zeit"].as_i64().unwrap_or(0) < PHONE_CONTEXT_SECS)
            .and_then(|v| v["text"].as_str().map(|t| t.lines().map(String::from).collect()))
            .unwrap_or_default();
        lines.push(format!("{role}: {}", text.replace('\n', " ")));
        let len = lines.len();
        if len > 30 {
            lines.drain(..len - 30);
        }
        let v = json!({"zeit": now, "text": lines.join("\n")});
        let _ = self.memory.set_profile(PHONE_LOG_KEY, &v.to_string());
    }

    async fn run_tool(&self, host: &dyn LinkHost, name: &str, input: &Value) -> Value {
        if !PHONE_TOOLS.contains(&name) {
            return json!({"ergebnis": format!("{name} gibt es auf dem Handy nicht."), "fehler": true});
        }
        let (out, err) = host.tool(name, input).await;
        json!({"ergebnis": out, "fehler": err})
    }

    /// Das Handy-Gespräch kommt mit an den PC (ältere App-Versionen schicken es beim Wechsel mit).
    fn store_phone_log(&self, verlauf: &Value) {
        for turn in verlauf.as_array().cloned().unwrap_or_default().iter().take(40) {
            self.append_phone_log(turn["rolle"].as_str().unwrap_or(""), turn["text"].as_str().unwrap_or(""));
        }
    }

    /// Bearbeitet eine Anfrage der App.
    pub async fn handle(&self, host: &dyn LinkHost, method: &str, path: &str, auth: Option<&str>, body: &Value) -> Response {
        self.handle_from(host, None, method, path, auth, body).await
    }

    /// Wie [`Self::handle`], mit der Adresse, von der die Anfrage kommt (für die Wache).
    pub async fn handle_from(
        &self,
        host: &dyn LinkHost,
        from: Option<std::net::IpAddr>,
        method: &str,
        path: &str,
        auth: Option<&str>,
        body: &Value,
    ) -> Response {
        if method == "GET" && path == "/hallo" {
            return ok(json!({"nova": "pc", "pc": pc_name(), "gekoppelt": self.paired()}));
        }
        // Sicherheitssperre: Von außen geht nichts mehr, bis er sie am PC aufhebt
        if crate::wache::wache().is_lockdown() {
            return fail(423, "Sicherheitssperre am PC ist an. Aufheben nur am PC.");
        }
        if method == "POST" && path == "/koppeln" {
            return self.pair(body, from);
        }
        if method == "POST" && path == "/koppeln-anfrage" {
            return self.pair_request(host, body, from);
        }
        if method == "POST" && path == "/sicher" {
            return Box::pin(self.sealed(host, body, from)).await;
        }
        if !self.authorized(auth) {
            return fail(401, "Nicht gekoppelt. Verbinde das Handy neu.");
        }
        *self.last_seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        // Nur ein Handy, auf dem Nova lebt, denkt und arbeitet: dann ist er dort angekommen (nicht zurückholen)
        if matches!(path, "/ki" | "/auftrag" | "/werkzeug" | "/sync") {
            *self.arrived.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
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
                    "mac": mac, "broadcast": broadcast, "relay_url": self.settings().relay_url,
                    "handy_auftraege": crate::handyfern::remote().pending_jobs(),
                }))
            }
            ("GET", "/kontext") => self.context(host),
            // Die App fragt: Redet er gerade mit Nova? (Der PC kann dafür kurz eine freie KI fragen.)
            ("POST", "/angesprochen") => {
                let s = self.settings();
                let yes = crate::angesprochen::check(
                    crate::angesprochen::client(),
                    &s,
                    body["text"].as_str().unwrap_or(""),
                    body["folgesatz"] == true,
                    body["zuletzt"].as_str().unwrap_or(""),
                )
                .await;
                ok(json!({"ja": yes}))
            }
            // Das Handy versteht einen Satz nicht selbst: der PC hilft mit seiner ganzen Kette
            // (ElevenLabs, Azure, freie KI, Whisper auf dem PC)
            ("POST", "/verstehen") => {
                use base64::Engine;
                let Ok(wav) = base64::engine::general_purpose::STANDARD.decode(body["wav"].as_str().unwrap_or("")) else {
                    return fail(400, "Aufnahme fehlt");
                };
                let pcm: Vec<i16> =
                    wav.get(44..).unwrap_or(&[]).chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                let s = self.settings();
                match crate::voice::transcribe_any(&s, wav, "audio/wav", Some(pcm)).await {
                    Ok(t) => ok(json!({"text": t})),
                    Err(e) => ok(json!({"text": "", "fehler": e.to_string()})),
                }
            }
            // Die App meldet: Nova ist jetzt wirklich auf dem Handy (oder nicht, z. B. weil Android es verhindert hat)
            ("POST", "/angekommen") => {
                if body["lebt"] != false {
                    *self.arrived.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
                }
                ok(json!({"ort": ort(host.location())}))
            }
            ("POST", "/werkzeug") => {
                let name = body["name"].as_str().unwrap_or("");
                ok(self.run_tool(host, name, &body["input"]).await)
            }
            // Nachholen, was auf dem Handy passiert ist (Werkzeuge, Gesprächszeilen), in der richtigen Reihenfolge
            ("POST", "/sync") => {
                let mut results = vec![];
                for op in body["ops"].as_array().cloned().unwrap_or_default().iter().take(200) {
                    match op["typ"].as_str() {
                        Some("werkzeug") => {
                            results.push(self.run_tool(host, op["name"].as_str().unwrap_or(""), &op["input"]).await)
                        }
                        Some("protokoll") => {
                            self.append_phone_log(op["rolle"].as_str().unwrap_or(""), op["text"].as_str().unwrap_or(""));
                            results.push(json!({"ergebnis": "ok", "fehler": false}));
                        }
                        _ => results.push(json!({"ergebnis": "unbekannt", "fehler": true})),
                    }
                }
                ok(json!({"ergebnisse": results}))
            }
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
            // Handy-Steuerung: neue Nachrichten am Handy, während Nova am PC lebt
            ("POST", "/meldung") => {
                let items = body["nachrichten"].as_array().cloned().unwrap_or_default();
                if let Some(say) = crate::handyfern::remote().add_messages(&items) {
                    if host.location() == Device::Pc {
                        host.phone_notice(&say);
                    }
                }
                ok(json!({"ok": true}))
            }
            ("POST", "/handy-ergebnis") => {
                crate::handyfern::remote().job_done(body["id"].as_str().unwrap_or(""));
                let answer = body["antwort"].as_str().unwrap_or("").trim();
                if !answer.is_empty() && host.location() == Device::Pc {
                    host.phone_notice(answer);
                }
                ok(json!({"ok": true}))
            }
            ("POST", "/ki") => {
                // Das Handy denkt mit den freien KIs des PCs (FreeLLMAPI), statt die bezahlte API zu benutzen.
                let s = self.settings();
                if !s.freellm_on() {
                    return fail(503, "Die freien KIs sind am PC nicht eingerichtet");
                }
                let mut req = body.clone();
                req["model"] = json!("auto");
                let free = crate::brain::FreeTransport::new(self.settings.clone());
                match crate::brain::Transport::send(&free, &s.freellm_key, None, &req).await {
                    Ok(v) => ok(v),
                    Err(e) => fail(502, &e.to_string()),
                }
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
                crate::handyfern::PHONE_ASKING.store(true, std::sync::atomic::Ordering::SeqCst);
                let antwort = host.ask(&framed).await;
                crate::handyfern::PHONE_ASKING.store(false, std::sync::atomic::Ordering::SeqCst);
                ok(json!({"antwort": antwort}))
            }
            _ => fail(404, "Unbekannt"),
        }
    }
}

#[cfg(test)]
mod brille_tests {
    #[test]
    fn schluessel_bleibt_gleich() {
        let d = std::env::temp_dir().join(format!("nova-brille-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = super::brille_schluessel(&d).unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(super::brille_schluessel(&d).unwrap(), a);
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

async fn serve_conn(link: Arc<Link>, host: Arc<dyn LinkHost>, mut sock: tokio::net::TcpStream, peer: std::net::IpAddr) {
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
    // Übers Netz nur Koppeln, Hallo und verschlüsselte Anfragen – nie ein Schlüssel im Klartext.
    let resp = if path == "/brille" && method == "POST" && peer.is_loopback() {
        // Die Brillen-App läuft auf demselben PC: nur von dort, nur mit Brillen-Schlüssel
        link.brille(host.as_ref(), auth.as_deref(), &body).await
    } else if matches!(path.as_str(), "/koppeln" | "/koppeln-anfrage" | "/hallo" | "/sicher") {
        link.handle_from(host.as_ref(), Some(peer), &method, &path, auth.as_deref(), &body).await
    } else {
        // Niemand Echtes fragt hier nach anderen Adressen: das sind Scanner oder Angreifer
        let what: String = format!("{method} {path}").chars().filter(|c| !c.is_control()).take(80).collect();
        crate::wache::wache().fehlversuch(peer, "unbekannte_anfrage", &format!("Fremde Anfrage an Novas Port: {what}"));
        fail(426, "Bitte die neue Nova-App (ab 0.9.1) installieren.")
    };
    let text = resp.body.to_string();
    let reason = match resp.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        423 => "Locked",
        426 => "Upgrade Required",
        429 => "Too Many Requests",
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

static SLOTS: std::sync::LazyLock<Arc<tokio::sync::Semaphore>> = std::sync::LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(32)));

/// Startet den kleinen Server (TCP) und die Antwort auf den Suchruf der App (UDP), beide auf Port 7341.
pub async fn serve(link: Arc<Link>, host: Arc<dyn LinkHost>) -> std::io::Result<()> {
    let udp = tokio::net::UdpSocket::bind(("0.0.0.0", PORT)).await?;
    tokio::spawn(async move {
        let mut buf = [0u8; 64];
        loop {
            if let Ok((n, from)) = udp.recv_from(&mut buf).await {
                if &buf[..n] == DISCOVER && !crate::wache::wache().gesperrt(from.ip()) && !crate::wache::wache().is_lockdown() {
                    let answer = json!({"nova": "pc", "port": PORT, "pc": pc_name()}).to_string();
                    let _ = udp.send_to(answer.as_bytes(), from).await;
                }
            }
        }
    });
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", PORT)).await?;
    loop {
        let (sock, peer) = listener.accept().await?;
        // Gesperrte Angreifer bekommen gar keine Antwort mehr
        if crate::wache::wache().gesperrt(peer.ip()) {
            drop(sock);
            continue;
        }
        // Höchstens 32 Verbindungen gleichzeitig: Wer Nova mit langsamen Verbindungen fluten will, blockiert so
        // nicht den ganzen PC (das echte Handy braucht eine oder zwei).
        let Ok(permit) = SLOTS.clone().try_acquire_owned() else {
            crate::wache::wache().fehlversuch(peer.ip(), "verbindungsflut", "Zu viele gleichzeitige Verbindungen an Novas Port.");
            drop(sock);
            continue;
        };
        let (link, host) = (link.clone(), host.clone());
        tokio::spawn(async move {
            serve_conn(link, host, sock, peer.ip()).await;
            drop(permit);
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Koppeln wie die App: Schlüsseltausch, Antwort entschlüsseln.
    fn pair_request(code: &str) -> (Value, p256::ecdh::EphemeralSecret) {
        use base64::Engine;
        use p256::pkcs8::EncodePublicKey;
        let secret = p256::ecdh::EphemeralSecret::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let der = secret.public_key().to_public_key_der().unwrap();
        (json!({"code": code, "pub": base64::engine::general_purpose::STANDARD.encode(der.as_bytes())}), secret)
    }

    fn pair_unpack(r: &Response, secret: &p256::ecdh::EphemeralSecret, code: &str) -> Value {
        use base64::Engine;
        let pc = base64::engine::general_purpose::STANDARD.decode(r.body["pub"].as_str().unwrap()).unwrap();
        let pc = p256::PublicKey::from_sec1_bytes(&pc).unwrap();
        let key = pairing_key(secret.diffie_hellman(&pc).raw_secret_bytes(), code);
        serde_json::from_slice(&crate::relay::open(&key, r.body["zu"].as_str().unwrap()).unwrap()).unwrap()
    }

    async fn koppeln(link: &Link, host: &dyn LinkHost, code: &str) -> Response {
        let (body, secret) = pair_request(code);
        let r = link.handle(host, "POST", "/koppeln", None, &body).await;
        if r.status != 200 {
            return r;
        }
        assert!(r.body.get("token").is_none(), "nichts im Klartext");
        let plain = pair_unpack(&r, &secret, code);
        Response { status: 200, body: plain }
    }

    fn sealed_req(token: &str, method: &str, path: &str, body: Value) -> Value {
        let req = json!({"id": random_token(), "zeit": chrono::Utc::now().timestamp(), "method": method, "path": path, "body": body});
        json!({"zu": crate::relay::seal(&crate::relay::keys(token).key, req.to_string().as_bytes())})
    }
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
        fn tool_definitions(&self) -> Vec<Value> {
            vec![json!({"name": "fakt_merken"}), json!({"name": "computer"})]
        }
        async fn tool(&self, name: &str, args: &Value) -> (String, bool) {
            self.asked.lock().unwrap().push(format!("{name}:{args}"));
            ("Gemerkt.".into(), false)
        }
        fn calendar(&self, _days: i64) -> Value {
            json!([])
        }
    }

    /// Die Sicherheitssperre gilt für ganz Nova: Tests, die Anfragen schicken, laufen darum nacheinander.
    pub(crate) static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Nur für Tests der Brille: was die „Spracherkennung“ der Reihe nach versteht (statt eines echten Dienstes).
    pub(crate) static BRILLE_TEST_TEXTE: std::sync::Mutex<Option<std::collections::VecDeque<String>>> = std::sync::Mutex::new(None);
    /// Nur für Tests der Brille: der Ton, den die „Stimme“ liefert (base64, Art).
    pub(crate) static BRILLE_TEST_TON: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

    pub(crate) fn brille_test_text() -> Option<String> {
        let mut g = BRILLE_TEST_TEXTE.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().map(|q| q.pop_front().unwrap_or_default())
    }

    pub(crate) fn brille_test_ton() -> Option<(String, String)> {
        BRILLE_TEST_TON.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn setup() -> (Link, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings { anthropic_api_key: "sk-test".into(), ..Default::default() };
        let link = Link::new(Arc::new(RwLock::new(s)), dir.path().join("s.json"), Memory::new(Db::in_memory().unwrap()));
        (link, dir)
    }

    /// Handy-Seite des Koppelns ohne Code (wie `PcLink.kt`): Zusage, PC-Schlüssel, Aufdecken, Prüfzahl.
    struct AppSide {
        secret: p256::SecretKey,
        der: Vec<u8>,
        id: String,
    }

    impl AppSide {
        fn new(id: &str) -> Self {
            use p256::pkcs8::EncodePublicKey;
            let secret = p256::SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
            let der = secret.public_key().to_public_key_der().unwrap().as_bytes().to_vec();
            Self { secret, der, id: id.into() }
        }
        fn commit(&self) -> String {
            use base64::Engine;
            use sha2::{Digest, Sha256};
            base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&self.der))
        }
        fn ask(&self, reveal: bool) -> Value {
            use base64::Engine;
            let mut v = json!({"id": self.id, "geraet": "HONOR 400 Lite", "zusage": self.commit()});
            if reveal {
                v["pub"] = json!(base64::engine::general_purpose::STANDARD.encode(&self.der));
            }
            v
        }
        fn zahl(&self, pc_pub_b64: &str) -> String {
            use base64::Engine;
            pruefzahl(&self.der, &base64::engine::general_purpose::STANDARD.decode(pc_pub_b64).unwrap())
        }
        fn open(&self, pc_pub_b64: &str, zu: &str) -> Option<Value> {
            use base64::Engine;
            let pc = p256::PublicKey::from_sec1_bytes(&base64::engine::general_purpose::STANDARD.decode(pc_pub_b64).unwrap()).unwrap();
            let shared = p256::ecdh::diffie_hellman(self.secret.to_nonzero_scalar(), pc.as_affine());
            let key = pairing_key(shared.raw_secret_bytes(), "ohne-code");
            serde_json::from_slice(&crate::relay::open(&key, zu)?).ok()
        }
    }

    #[derive(Default)]
    struct PairHost {
        asked: Mutex<Vec<(String, String)>>,
    }

    #[async_trait]
    impl LinkHost for PairHost {
        fn location(&self) -> Device {
            Device::Pc
        }
        fn since(&self) -> i64 {
            0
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
        fn pair_request(&self, device: &str, zahl: &str) {
            self.asked.lock().unwrap().push((device.into(), zahl.into()));
        }
    }

    #[tokio::test]
    async fn pairing_without_code_needs_his_ok() {
        let _serial = SERIAL.lock().await;
        let (link, _dir) = setup();
        let host = PairHost::default();
        let app = AppSide::new("abcdef123");
        // 1. Zusage → PC-Schlüssel, noch keine Frage am PC
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &app.ask(false)).await;
        assert_eq!(r.body["status"], "wartet");
        let pc_pub = r.body["pub"].as_str().unwrap().to_string();
        assert!(link.pending_request().is_none() && host.asked.lock().unwrap().is_empty());
        assert!(!link.answer_request(true), "erst nach dem Aufdecken");
        // 2. Aufdecken → PC fragt ihn mit derselben Prüfzahl, die das Handy zeigt
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &app.ask(true)).await;
        assert_eq!(r.body["status"], "wartet");
        assert_eq!(link.pending_request().as_deref(), Some("HONOR 400 Lite"));
        let (dev, zahl) = host.asked.lock().unwrap()[0].clone();
        assert_eq!(dev, "HONOR 400 Lite");
        assert_eq!(zahl, app.zahl(&pc_pub));
        assert_eq!(zahl.len(), 4);
        // ein zweites Gerät muss warten
        let other = AppSide::new("zzzzzzzz9");
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &other.ask(false)).await;
        assert_eq!(r.status, 429);
        assert!(link.answer_request(true));
        // Ein Angreifer, der die Kennung und Zusage mitgehört hat, fragt zuerst ab: er bekommt nur Datenmüll
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &app.ask(false)).await;
        assert_eq!(r.body["status"], "ok");
        assert!(r.body.get("code").is_none() && r.body.get("token").is_none(), "nichts im Klartext");
        assert!(other.open(&pc_pub, r.body["zu"].as_str().unwrap()).is_none(), "fremder Schlüssel kann es nicht öffnen");
        let plain = app.open(&pc_pub, r.body["zu"].as_str().unwrap()).unwrap();
        assert_eq!(plain["anthropic_api_key"], "sk-test");
        assert!(link.paired());
        // abgelehnt
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &other.ask(false)).await;
        let pc2 = r.body["pub"].as_str().unwrap().to_string();
        link.handle(&host, "POST", "/koppeln-anfrage", None, &other.ask(true)).await;
        assert_ne!(other.zahl(&pc2), "");
        assert!(link.answer_request(false));
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &other.ask(false)).await;
        assert_eq!(r.body["status"], "abgelehnt");
    }

    /// Wer sich dazwischenschaltet und einen anderen Schlüssel aufdeckt als zugesagt, fliegt raus.
    #[tokio::test]
    async fn pairing_rejects_swapped_key() {
        let _serial = SERIAL.lock().await;
        let (link, _dir) = setup();
        let host = PairHost::default();
        let app = AppSide::new("abcdef999");
        link.handle(&host, "POST", "/koppeln-anfrage", None, &app.ask(false)).await;
        let evil = AppSide::new("abcdef999");
        let mut swapped = app.ask(false);
        swapped["pub"] = evil.ask(true)["pub"].clone();
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &swapped).await;
        assert_eq!(r.status, 403);
        assert!(link.pending_request().is_none() && host.asked.lock().unwrap().is_empty());
        // ohne Zusage (alte App) geht es gar nicht
        let r = link.handle(&host, "POST", "/koppeln-anfrage", None, &json!({"id": "abcdefgh1", "geraet": "x"})).await;
        assert_eq!(r.status, 400);
    }

    #[tokio::test]
    async fn lockdown_closes_everything() {
        let _serial = SERIAL.lock().await;
        let (link, _dir) = setup();
        let host = Host::default();
        let code = link.start_pairing();
        let w = crate::wache::wache();
        w.lockdown("Test");
        let r = koppeln(&link, &host, &code).await;
        assert_eq!(r.status, 423);
        let r = link.handle(&host, "GET", "/hallo", None, &Value::Null).await;
        assert_eq!(r.status, 200, "Hallo bleibt, damit die App die Sperre anzeigen kann");
        w.unlock();
        assert_eq!(koppeln(&link, &host, &code).await.status, 200);
    }

    #[tokio::test]
    async fn pairing_then_switching() {
        let _serial = SERIAL.lock().await;
        let (link, _dir) = setup();
        let host = Host::default();
        let r = link.handle(&host, "GET", "/status", None, &Value::Null).await;
        assert_eq!(r.status, 401);
        let r = koppeln(&link, &host, "123").await;
        assert_eq!(r.status, 403);

        let code = link.start_pairing();
        assert_eq!(code.len(), 6);
        let r = koppeln(&link, &host, &code).await;
        assert_eq!(r.status, 200);
        assert_eq!(r.body["anthropic_api_key"], "sk-test");
        let token = r.body["token"].as_str().unwrap().to_string();
        assert!(link.paired() && link.phone_alive());
        // Code gilt nur einmal
        let r = koppeln(&link, &host, &code).await;
        assert_eq!(r.status, 403);

        let auth = format!("Bearer {token}");
        let t0 = Instant::now();
        let r = link.handle(&host, "POST", "/wechsel", Some(&auth), &json!({"ort": "handy"})).await;
        assert_eq!(r.body["ort"], "handy");
        assert!(!link.arrived_since(t0), "noch nicht bestätigt");
        link.handle(&host, "POST", "/angekommen", Some(&auth), &json!({"lebt": false})).await;
        assert!(!link.arrived_since(t0));
        let r = link.handle(&host, "POST", "/angekommen", Some(&auth), &json!({"lebt": true})).await;
        assert_eq!(r.body["ort"], "handy");
        assert!(link.arrived_since(t0));
        let r = link.handle(&host, "POST", "/angesprochen", Some(&auth), &json!({"text": "Nova, mach Musik an"})).await;
        assert_eq!(r.body["ja"], true);
        let r = link.handle(&host, "POST", "/angesprochen", Some(&auth), &json!({"text": "Ja okay", "folgesatz": true})).await;
        assert_eq!(r.body["ja"], false);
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
        // Das Handy bekommt den Brillen-Schlüssel, damit es der Brille ohne PC helfen kann
        assert_eq!(r.body["schluessel"]["brille_schluessel"].as_str().unwrap(), link.brille_web_schluessel(false).unwrap());
        // nur freigegebene Werkzeuge gehen ans Handy
        assert_eq!(r.body["werkzeuge"].as_array().unwrap().len(), 1);
        let r = link.handle(&host, "POST", "/werkzeug", Some(&auth), &json!({"name": "computer", "input": {}})).await;
        assert_eq!(r.body["fehler"], true);
        let r = link
            .handle(
                &host,
                "POST",
                "/sync",
                Some(&auth),
                &json!({"ops": [
                    {"typ": "protokoll", "rolle": "varo", "text": "Setz die Maus auf die Wunschliste"},
                    {"typ": "werkzeug", "name": "fakt_merken", "input": {"inhalt": "x"}}
                ]}),
            )
            .await;
        assert_eq!(r.body["ergebnisse"][1]["ergebnis"], "Gemerkt.");
        assert!(link.phone_context().unwrap().contains("Wunschliste"));

        let r = link.handle(&host, "POST", "/auftrag", Some(&auth), &json!({"text": "mach Spotify an"})).await;
        assert_eq!(r.body["antwort"], "Erledigt.");
        assert!(host.asked.lock().unwrap().iter().any(|a| a.contains("mach Spotify an")));

        let r = link.handle(&host, "GET", "/status", Some("Bearer falsch"), &Value::Null).await;
        assert_eq!(r.status, 401);
    }

    #[tokio::test]
    async fn too_many_wrong_codes() {
        let _serial = SERIAL.lock().await;
        let (link, _dir) = setup();
        let host = Host::default();
        let code = link.start_pairing();
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..MAX_TRIES {
            koppeln(&link, &host, &wrong).await;
        }
        let r = koppeln(&link, &host, &code).await;
        assert_eq!(r.status, 403);
    }

    /// Echter Netzwerk-Test: Suchruf per UDP, dann Koppeln und Status über HTTP – wie die App es macht.
    #[tokio::test]
    async fn real_sockets() {
        let _serial = SERIAL.lock().await;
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
        // Alte App ohne Schlüsseltausch wird abgewiesen
        let resp = client.post(format!("{base}/koppeln")).json(&json!({"code": code})).send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let (body, secret) = pair_request(&code);
        let resp = client.post(format!("{base}/koppeln")).json(&body).send().await.unwrap();
        let r = Response { status: 200, body: resp.json().await.unwrap() };
        let plain = pair_unpack(&r, &secret, &code);
        let token = plain["token"].as_str().unwrap();
        // Klartext-Anfragen gehen übers Netz gar nicht mehr, auch nicht mit Schlüssel
        let resp = client.get(format!("{base}/status")).bearer_auth(token).send().await.unwrap();
        assert_eq!(resp.status(), 426);
        let req = sealed_req(token, "GET", "/status", Value::Null);
        let resp = client.post(format!("{base}/sicher")).json(&req).send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let outer: Value = resp.json().await.unwrap();
        let inner: Value = serde_json::from_slice(
            &crate::relay::open(&crate::relay::keys(token).key, outer["zu"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(inner["status"], 200);
        assert_eq!(inner["body"]["ort"], "pc");
        // Dieselbe Anfrage nochmal (mitgeschnitten und wiederholt) wird abgelehnt
        let resp = client.post(format!("{base}/sicher")).json(&req).send().await.unwrap();
        assert_eq!(resp.status(), 401);
        // Fremder Schlüssel
        let resp = client.post(format!("{base}/sicher")).json(&sealed_req("falsch", "GET", "/status", Value::Null)).send().await.unwrap();
        assert_eq!(resp.status(), 401);
    }

    /// Feste Werte, die `PcLinkTest.kt` genauso nachrechnet (App-Schlüssel 1…1, PC-Schlüssel 2…2, Code 123456).
    #[test]
    fn pairing_key_same_as_app() {
        let app = p256::SecretKey::from_slice(&[0x11; 32]).unwrap();
        let pc = p256::SecretKey::from_slice(&[0x22; 32]).unwrap();
        let shared = p256::ecdh::diffie_hellman(app.to_nonzero_scalar(), pc.public_key().as_affine());
        let key = pairing_key(shared.raw_secret_bytes(), "123456");
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(
            hex(p256::EncodedPoint::from(pc.public_key()).as_bytes()),
            "04d65a93977caa3d1b081852ff57a79e465f1660577304baead505dd3a48589cf350185e895372df6221ea3a137557e473fddb6755f05bd507c3c533fce9c91285"
        );
        assert_eq!(hex(&key), "ae0c02dd377ce98d21bd520d8929e0e79850e1871ec71a41b4dfacbe6ae3652f");
    }

    /// Gleicher Wert wie `PcLinkTest.sameCheckNumberAsPc`.
    #[test]
    fn pruefzahl_same_as_app() {
        let pc = (0..65)
            .map(|i| u8::from_str_radix(&"04d65a93977caa3d1b081852ff57a79e465f1660577304baead505dd3a48589cf350185e895372df6221ea3a137557e473fddb6755f05bd507c3c533fce9c91285"[i * 2..i * 2 + 2], 16).unwrap())
            .collect::<Vec<u8>>();
        assert_eq!(pruefzahl(&[1, 2, 3], &pc), "0091");
    }

    #[test]
    fn parses_http() {
        let raw = b"POST /wechsel?x=1 HTTP/1.1\r\nAuthorization: Bearer abc\r\nContent-Length: 2\r\n\r\n{}";
        let (m, p, a, start, len) = parse_request(raw).unwrap();
        assert_eq!((m.as_str(), p.as_str(), a.as_deref(), len), ("POST", "/wechsel", Some("Bearer abc"), 2));
        assert_eq!(&raw[start..start + len], b"{}");
    }
}
