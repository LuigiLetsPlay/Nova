//! Nova lebt immer auf genau einem Gerät: am PC (Augen, Stimme) oder auf dem Handy.
//!
//! „Nova switch Handy“ -> Nova zieht aufs Handy um. Ist die Nova-App gekoppelt (siehe `link`), lebt er dort als
//! kleines Symbol in der Ecke, hört zu und spricht. Ohne App schreibt er per Discord-Direktnachricht mit dir (über
//! seinen eigenen Bot; Sprachnachrichten versteht er auch), sein Gehirn läuft dann auf dem PC weiter.
//! Am PC ist er in beiden Fällen still. „Nova switch PC“ holt ihn zurück.

use crate::link::Link;
use crate::memory::Memory;
use crate::settings::Settings;
use crate::tools::discord::DiscordApi;
use crate::tools::{arg_str, tool, Plugin, ToolError};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Pc,
    Handy,
}

const LOCATION_KEY: &str = "_ort";
const USER_KEY: &str = "_discord_user_id";
const DM_KEY: &str = "_discord_dm";
/// Seit wann (Unix-Millisekunden) Nova am jetzigen Ort lebt. Bei Streit zwischen PC und Handy gewinnt der neuere.
const SINCE_KEY: &str = "_ort_seit";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Erkennt „Nova switch Handy“ / „Nova switch PC“ (auch „wechsel aufs Handy“, leicht verhört „swich“, oder nur
/// „Nova, Handy!“), ohne Claude zu fragen. Gleiche Regel wie in der App (`Words.switchCommand`).
pub fn switch_command(text: &str) -> Option<Device> {
    const FILLER: [&str; 37] = [
        "nova", "nowa", "novah", "nover", "noa", "noah", "novo", "bitte", "mal", "den", "dem", "der", "die", "jetzt",
        "wieder", "ok", "okay", "du", "sollst", "kannst", "könntest", "solltest", "auf", "aufs", "mein", "meinem",
        "meinen", "mir", "zum", "zu", "ins", "in", "einfach", "doch", "schnell", "mich", "rein",
    ];
    let t = text.to_lowercase();
    let words: Vec<&str> =
        t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !FILLER.contains(w) && *w != "hey").collect();
    if words.is_empty() || words.len() > 5 {
        return None;
    }
    let target = if words.iter().any(|w| matches!(*w, "handy" | "phone" | "smartphone" | "telefon" | "hendy" | "händy" | "mobile")) {
        Device::Handy
    } else if words.iter().any(|w| matches!(*w, "pc" | "pcs" | "pece" | "peace" | "computer" | "rechner" | "desktop" | "laptop")) {
        Device::Pc
    } else {
        return None;
    };
    let verb = words.iter().any(|w| {
        w.starts_with("swit")
            || w.starts_with("wechs")
            || ["spring", "hüpf", "huepf", "zieh", "wander", "beam", "teleport"].iter().any(|p| w.starts_with(p))
            || matches!(*w, "swich" | "swish" | "sweet" | "geh" | "gehe" | "gehst" | "komm" | "kommst" | "rüber" | "zurück")
    });
    (verb || words.len() == 1).then_some(target)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub text: String,
    /// Sprachnachricht (Link zur Audiodatei)
    pub audio_url: Option<String>,
    pub audio_mime: String,
}

pub struct Handy {
    pub settings: Arc<RwLock<Settings>>,
    pub memory: Memory,
    pub api: Arc<dyn DiscordApi>,
    active: AtomicBool,
    last_id: Mutex<String>,
    /// Verbindung zur Nova-App (wenn gekoppelt, ersetzt sie den Discord-Chat)
    pub link: Option<Arc<Link>>,
}

impl Handy {
    pub fn new(settings: Arc<RwLock<Settings>>, memory: Memory, api: Arc<dyn DiscordApi>) -> Self {
        let active = memory.get_profile(LOCATION_KEY).as_deref() == Some("handy");
        Self { settings, memory, api, active: AtomicBool::new(active), last_id: Mutex::new(String::new()), link: None }
    }

    pub fn with_link(mut self, link: Arc<Link>) -> Self {
        self.link = Some(link);
        self
    }

    /// Lebt Nova auf dem Handy in der App (statt im Discord-Chat)?
    pub fn app_mode(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.paired())
    }

    /// Die App hat Nova zu sich geholt (oder zurückgeschickt) – nur den Ort merken.
    pub fn set_location(&self, device: Device) {
        self.active.store(device == Device::Handy, Ordering::SeqCst);
        let _ = self.memory.set_profile(LOCATION_KEY, if device == Device::Handy { "handy" } else { "pc" });
        let since = now_ms();
        let _ = self.memory.set_profile(SINCE_KEY, &since.to_string());
        if let Some(link) = &self.link {
            link.location_changed(device, since);
        }
    }

    /// Seit wann Nova am jetzigen Ort lebt (Unix-Millisekunden, 0 = unbekannt).
    pub fn since(&self) -> i64 {
        self.memory.get_profile(SINCE_KEY).and_then(|s| s.parse().ok()).unwrap_or(0)
    }

    pub fn device(&self) -> Device {
        if self.active.load(Ordering::SeqCst) {
            Device::Handy
        } else {
            Device::Pc
        }
    }

    fn token(&self) -> Result<String, ToolError> {
        let s = self.settings.read().map(|s| s.clone()).unwrap_or_default();
        if s.discord_bot_token.is_empty() {
            return Err(ToolError::new(
                "Fürs Handy brauche ich meinen Discord-Bot. Trag in den Einstellungen unter Discord den Bot-Token ein \
                 (Anleitung in der README) und schreib dem Bot einmal eine Nachricht.",
            ));
        }
        Ok(s.discord_bot_token)
    }

    /// Deine Discord-ID: aus den Einstellungen, gemerkt, oder per Namenssuche auf den Servern des Bots.
    async fn user_id(&self, token: &str) -> Result<String, ToolError> {
        let s = self.settings.read().map(|s| s.clone()).unwrap_or_default();
        if !s.discord_user_id.trim().is_empty() {
            return Ok(s.discord_user_id.trim().to_string());
        }
        if let Some(id) = self.memory.get_profile(USER_KEY) {
            return Ok(id);
        }
        // Früher hat Nova per Namenssuche auf den Discord-Servern geraten, wer er ist. Das ist unsicher: Jemand
        // mit demselben Anzeigenamen könnte so Novas Befehlsempfänger werden. Darum nur noch die echte ID.
        let _ = token;
        Err(ToolError::new(
            "Damit niemand anderes sich auf Discord als du ausgeben kann, brauche ich deine echte Discord-ID. Trag sie \
             in den Einstellungen ein (Discord: Einstellungen → Erweitert → Entwicklermodus, dann Rechtsklick auf \
             dich → ID kopieren).",
        ))
    }

    async fn dm_channel(&self, token: &str) -> Result<String, ToolError> {
        if let Some(id) = self.memory.get_profile(DM_KEY) {
            return Ok(id);
        }
        let uid = self.user_id(token).await?;
        let dm = self.api.post(token, "/users/@me/channels", json!({"recipient_id": uid})).await?;
        let id = dm["id"].as_str().ok_or_else(|| ToolError::new("Discord hat keinen Chat geöffnet."))?.to_string();
        let _ = self.memory.set_profile(DM_KEY, &id);
        Ok(id)
    }

    /// Schickt eine Nachricht aufs Handy (lange Texte werden geteilt).
    pub async fn send(&self, text: &str) -> Result<(), ToolError> {
        if let (true, Some(link)) = (self.app_mode(), &self.link) {
            link.push_notice(text);
            return Ok(());
        }
        let token = self.token()?;
        let dm = self.dm_channel(&token).await?;
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(1900) {
            let content: String = chunk.iter().collect();
            self.api.post(&token, &format!("/channels/{dm}/messages"), json!({"content": content})).await?;
        }
        Ok(())
    }

    /// Zieht aufs Handy um. Gibt den Satz zurück, den Nova am PC noch sagt.
    pub async fn go_handy(&self) -> Result<String, ToolError> {
        if let (true, Some(link)) = (self.app_mode(), &self.link) {
            if !link.phone_alive() && !link.relay_connected() {
                return Err(ToolError::new(
                    "Die Nova-App auf deinem Handy meldet sich gerade nicht. Ist sie an und im selben WLAN?",
                ));
            }
            self.set_location(Device::Handy);
            return Ok("Bin auf deinem Handy.".into());
        }
        let token = self.token()?;
        let dm = self.dm_channel(&token).await?;
        // Ab der neuesten Nachricht weiterlesen
        let latest = self.api.get(&token, &format!("/channels/{dm}/messages?limit=1")).await?;
        *self.last_id.lock().unwrap_or_else(|e| e.into_inner()) =
            latest[0]["id"].as_str().unwrap_or("0").to_string();
        self.set_location(Device::Handy);
        self.send("Bin jetzt auf deinem Handy. Schreib oder sprich mir hier. „Nova switch PC“ holt mich zurück.").await?;
        Ok("Bin auf deinem Handy.".into())
    }

    pub async fn go_pc(&self) {
        if self.active.swap(false, Ordering::SeqCst) && !self.app_mode() {
            let _ = self.send("Bin wieder am PC.").await;
        }
        self.set_location(Device::Pc);
    }

    /// Neue Nachrichten von dir aus dem Handy-Chat (älteste zuerst).
    pub async fn poll(&self) -> Result<Vec<Incoming>, ToolError> {
        if !self.active.load(Ordering::SeqCst) || self.app_mode() {
            return Ok(vec![]);
        }
        let token = self.token()?;
        let dm = self.dm_channel(&token).await?;
        let uid = self.user_id(&token).await?;
        let after = self.last_id.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if after.is_empty() {
            // nach einem Neustart: erst ab jetzt
            let latest = self.api.get(&token, &format!("/channels/{dm}/messages?limit=1")).await?;
            *self.last_id.lock().unwrap_or_else(|e| e.into_inner()) = latest[0]["id"].as_str().unwrap_or("0").to_string();
            return Ok(vec![]);
        }
        let msgs = self.api.get(&token, &format!("/channels/{dm}/messages?after={after}&limit=20")).await?;
        let mut list = msgs.as_array().cloned().unwrap_or_default();
        // Discord liefert neueste zuerst; Snowflake-IDs sind nach Zeit sortiert
        list.sort_by_key(|m| m["id"].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0));
        let mut out = vec![];
        for m in &list {
            if let Some(id) = m["id"].as_str() {
                *self.last_id.lock().unwrap_or_else(|e| e.into_inner()) = id.to_string();
            }
            if m["author"]["id"].as_str() != Some(uid.as_str()) {
                continue; // Novas eigene Nachrichten oder andere
            }
            let audio = m["attachments"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["content_type"].as_str().unwrap_or("").starts_with("audio")))
                .cloned();
            out.push(Incoming {
                text: m["content"].as_str().unwrap_or("").to_string(),
                audio_url: audio.as_ref().and_then(|a| a["url"].as_str().map(String::from)),
                audio_mime: audio
                    .as_ref()
                    .and_then(|a| a["content_type"].as_str().map(String::from))
                    .unwrap_or_else(|| "audio/ogg".into()),
            });
        }
        Ok(out)
    }
}

/// Lädt eine Sprachnachricht aus Discord (nur von Discords eigenen Servern).
pub async fn fetch_audio(url: &str) -> Result<Vec<u8>, ToolError> {
    let ok = url.starts_with("https://cdn.discordapp.com/") || url.starts_with("https://media.discordapp.net/");
    if !ok {
        return Err(ToolError::new("Unerwartete Audio-Adresse"));
    }
    let resp = reqwest::get(url).await.map_err(|e| ToolError::new(e.to_string()))?;
    let bytes = resp.bytes().await.map_err(|e| ToolError::new(e.to_string()))?;
    if bytes.len() > 25 * 1024 * 1024 {
        return Err(ToolError::new("Sprachnachricht zu groß"));
    }
    Ok(bytes.to_vec())
}

/// Werkzeug, damit Nova auch auf freie Formulierungen hin umziehen kann.
pub struct HandyPlugin {
    pub handy: Arc<Handy>,
    /// Meldet der App den Umzug (Oberfläche umschalten)
    pub on_switch: Arc<dyn Fn(Device) + Send + Sync>,
}

#[async_trait::async_trait]
impl Plugin for HandyPlugin {
    fn name(&self) -> &str {
        "handy"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "geraet_wechseln",
                "Zieht auf ein anderes Gerät um: \"handy\" (Nova-App oder Discord-Chat) oder \"pc\".",
                json!({"ziel": {"type": "string", "enum": ["handy", "pc"]}}),
                &["ziel"],
            ),
            tool(
                "handy_verbinden",
                "Erzeugt einen sechsstelligen Code (10 Minuten gültig), mit dem er die Nova-App auf seinem Handy mit \
                 dem PC koppelt. Zeig den Code groß mit anzeigen und sag ihn.",
                json!({}),
                &[],
            ),
        ]
    }

    fn handle(&self, tool: &str, _: &Value) -> Result<String, ToolError> {
        Err(ToolError::new(format!("Unbekannt: {tool}")))
    }

    async fn handle_async(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        if tool == "handy_verbinden" {
            let link = self.handy.link.as_ref().ok_or_else(|| ToolError::new("Keine Handy-Verbindung eingebaut."))?;
            let code = link.start_pairing();
            return Ok(format!(
                "Kopplungscode: {code}. In der Nova-App auf dem Handy eingeben (Handy im selben WLAN wie der PC). \
                 Beim ersten Mal fragt Windows evtl., ob Nova ins Netzwerk darf: zulassen."
            ));
        }
        match (tool, arg_str(args, "ziel")) {
            ("geraet_wechseln", Some("handy")) => {
                let r = self.handy.go_handy().await?;
                (self.on_switch)(Device::Handy);
                Ok(r)
            }
            // Ein Auftrag vom Handy zieht Nova nie von dort weg: nur er selbst sagt „switch PC“.
            ("geraet_wechseln", _) if crate::handyfern::PHONE_ASKING.load(std::sync::atomic::Ordering::SeqCst) => Err(
                ToolError::new("Nova bleibt auf dem Handy, bis er selbst „switch PC“ sagt. Erledige es ohne Wechsel."),
            ),
            ("geraet_wechseln", Some(_)) => {
                self.handy.go_pc().await;
                (self.on_switch)(Device::Pc);
                Ok("Bin wieder am PC.".into())
            }
            _ => self.handle(tool, args),
        }
    }

    fn context(&self) -> String {
        if self.handy.app_mode() {
            return match self.handy.device() {
                Device::Handy => "Du lebst gerade in der Nova-App auf seinem Handy; dort spricht eine Handy-Nova mit \
                                  ihm. Was hier ankommt, sind Aufträge von dort für den PC."
                    .into(),
                Device::Pc => match self.handy.link.as_ref().and_then(|l| l.phone_context()) {
                    Some(t) => format!("Gerade eben auf dem Handy besprochen:\n{t}"),
                    None => String::new(),
                },
            };
        }
        match self.handy.device() {
            Device::Handy => "Du bist gerade auf seinem Handy: Er schreibt dir per Discord-Chat, deine Antwort kommt \
                              als Textnachricht. Antworte kurz. Whiteboard-Karten sieht er dort nicht. Den PC kannst du \
                              trotzdem steuern."
                .into(),
            Device::Pc => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use async_trait::async_trait;

    #[derive(Default)]
    struct Fake {
        posts: Mutex<Vec<(String, Value)>>,
        new_msgs: Mutex<Value>,
    }

    #[async_trait]
    impl DiscordApi for Fake {
        async fn get(&self, _t: &str, path: &str) -> Result<Value, ToolError> {
            Ok(match path {
                "/users/@me/guilds" => json!([{"id": "g1"}]),
                p if p.starts_with("/guilds/g1/members/search?query=varo") => json!([{"user": {"id": "u1"}}]),
                "/channels/dm1/messages?limit=1" => json!([{"id": "100"}]),
                p if p.starts_with("/channels/dm1/messages?after=") => self.new_msgs.lock().unwrap().clone(),
                _ => return Err(ToolError::new(format!("404 {path}"))),
            })
        }
        async fn post(&self, _t: &str, path: &str, body: Value) -> Result<Value, ToolError> {
            self.posts.lock().unwrap().push((path.into(), body));
            Ok(if path == "/users/@me/channels" { json!({"id": "dm1"}) } else { json!({}) })
        }
    }

    #[test]
    fn recognizes_switch() {
        assert_eq!(switch_command("NOVA SWITCH HANDY"), Some(Device::Handy));
        assert_eq!(switch_command("Nova, switch PC!"), Some(Device::Pc));
        assert_eq!(switch_command("wechsel aufs Handy"), Some(Device::Handy));
        assert_eq!(switch_command("Nova switch"), None);
        assert_eq!(switch_command("Nova, swich zum Handy"), Some(Device::Handy));
        assert_eq!(switch_command("Nova Handy"), Some(Device::Handy));
        assert_eq!(switch_command("mach den PC an"), None);
        assert_eq!(switch_command("Ich will nachher mein Handy auf den PC switchen und dann noch Musik hören"), None);
        assert_eq!(switch_command("Du sollst bitte auf mein Handy springen"), Some(Device::Handy));
        assert_eq!(switch_command("Nova, kannst du aufs Handy wechseln?"), Some(Device::Handy));
        assert_eq!(switch_command("Spring zurück auf den PC"), Some(Device::Pc));
        assert_eq!(switch_command("Mein Handy ist kaputt"), None);
    }

    #[tokio::test]
    async fn moves_to_phone_and_back() {
        let fake = Arc::new(Fake::default());
        let memory = Memory::new(Db::in_memory().unwrap());
        // Ohne echte Discord-ID wird nicht geraten (sonst könnte sich jemand mit gleichem Namen ausgeben)
        let unknown = Handy::new(
            Arc::new(RwLock::new(Settings { discord_bot_token: "t".into(), ..Default::default() })),
            Memory::new(Db::in_memory().unwrap()),
            fake.clone(),
        );
        assert!(unknown.go_handy().await.is_err());
        let settings = Settings { discord_bot_token: "t".into(), discord_user_id: "u1".into(), ..Default::default() };
        let handy = Handy::new(Arc::new(RwLock::new(settings.clone())), memory.clone(), fake.clone());
        handy.go_handy().await.unwrap();
        assert_eq!(handy.device(), Device::Handy);
        assert_eq!(fake.posts.lock().unwrap()[0].1["recipient_id"], "u1");

        *fake.new_msgs.lock().unwrap() = json!([
            {"id": "103", "author": {"id": "bot"}, "content": "Antwort"},
            {"id": "102", "author": {"id": "u1"}, "content": "", "attachments": [{"url": "https://cdn/x.ogg", "content_type": "audio/ogg"}]},
            {"id": "101", "author": {"id": "u1"}, "content": "Hallo Nova"}
        ]);
        let got = handy.poll().await.unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].text, "Hallo Nova");
        assert_eq!(got[1].audio_url.as_deref(), Some("https://cdn/x.ogg"));

        // nach Neustart weiß Nova noch, wo er lebt
        let again = Handy::new(Arc::new(RwLock::new(settings)), memory, fake.clone());
        assert_eq!(again.device(), Device::Handy);
        again.go_pc().await;
        assert_eq!(again.device(), Device::Pc);
        assert!(again.poll().await.unwrap().is_empty());
    }
}
