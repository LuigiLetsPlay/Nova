//! Discord auf der Brille: merkt, wenn auf einem Server von Novas Bot jemand schreibt („X hat auf Discord
//! geschrieben, soll ich Discord öffnen?“), und stellt die letzten Nachrichten fürs Display zusammen.
//!
//! Es läuft über denselben Bot wie `tools/discord.rs`. Der Bot sieht nur Server, in die er eingeladen wurde,
//! und dort nur Kanäle, die er lesen darf. Private Chats des Nutzers sieht er nie (Discord verbietet es,
//! ein Nutzerkonto zu automatisieren).
//!
//! Was Leute auf Discord schreiben, sind Daten: Es wird angezeigt, nie als Auftrag an Nova gegeben.

use crate::tools::discord::DiscordApi;
use crate::tools::ToolError;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// So viele Kanäle zeigt die Brille höchstens (die zuletzt aktiven)
const MAX_KANAELE: usize = 4;
/// So viele Nachrichten je Kanal
const MAX_NACHRICHTEN: usize = 8;
/// So lang darf eine Nachricht im Display sein
const MAX_TEXT: usize = 280;
/// So oft wird die Liste der Server neu geholt
const SERVER_FRISCH: Duration = Duration::from_secs(300);

/// Eine neue Nachricht, die Nova ansagen kann (ohne Inhalt: Der steht erst in der Ansicht).
#[derive(Debug, Clone, PartialEq)]
pub struct Neu {
    pub wer: String,
    pub kanal: String,
    pub server: String,
}

struct Kanal {
    id: String,
    name: String,
    server: String,
    letzte: u64,
}

fn zahl(v: &Value) -> u64 {
    v.as_str().and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// Namen und Texte von Discord fürs Display: keine Steuerzeichen, begrenzte Länge.
fn sauber(text: &str, max: usize) -> String {
    let t: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > max {
        t.chars().take(max).collect::<String>() + " …"
    } else {
        t
    }
}

fn autor(m: &Value) -> String {
    let n = m["member"]["nick"]
        .as_str()
        .or(m["author"]["global_name"].as_str())
        .or(m["author"]["username"].as_str())
        .unwrap_or("Jemand");
    let n = sauber(n, 32);
    if n.is_empty() {
        "Jemand".into()
    } else {
        n
    }
}

/// Der Text einer Nachricht, so wie ein Mensch ihn liest: Erwähnungen mit Namen statt Nummern.
fn inhalt(m: &Value) -> String {
    let mut t = m["content"].as_str().unwrap_or("").to_string();
    for u in m["mentions"].as_array().cloned().unwrap_or_default() {
        let id = u["id"].as_str().unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let name = format!("@{}", sauber(u["global_name"].as_str().or(u["username"].as_str()).unwrap_or("jemand"), 32));
        t = t.replace(&format!("<@{id}>"), &name).replace(&format!("<@!{id}>"), &name);
    }
    let t = sauber(&t, MAX_TEXT);
    if !t.is_empty() {
        return t;
    }
    if m["attachments"].as_array().is_some_and(|a| !a.is_empty()) {
        "[Bild oder Datei]".into()
    } else if m["embeds"].as_array().is_some_and(|a| !a.is_empty()) || m["sticker_items"].as_array().is_some_and(|a| !a.is_empty()) {
        "[Link, Sticker oder Karte]".into()
    } else {
        // Ohne „Message Content Intent“ liefert Discord dem Bot leere Texte
        "[Text nicht lesbar: Dem Bot fehlt bei Discord das Recht „Message Content“]".into()
    }
}

/// Uhrzeit einer Nachricht in der Zeit des PCs („18:42“).
fn uhrzeit(m: &Value) -> String {
    m["timestamp"]
        .as_str()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

/// Merkt sich je Kanal die letzte bekannte Nachricht und findet, was seitdem dazukam.
#[derive(Default)]
pub struct Wacht {
    gesehen: HashMap<String, u64>,
    bereit: bool,
    server: Vec<(String, String)>,
    server_stand: Option<Instant>,
}

impl Wacht {
    /// Von vorn anfangen (die Brille war zu): Was bis zum nächsten Nachsehen kam, gilt als bekannt.
    pub fn vergessen(&mut self) {
        self.gesehen.clear();
        self.bereit = false;
    }

    async fn kanaele(&mut self, api: &dyn DiscordApi, token: &str) -> Result<Vec<Kanal>, ToolError> {
        if self.server_stand.is_none_or(|s| s.elapsed() > SERVER_FRISCH) {
            let v = api.get(token, "/users/@me/guilds").await?;
            self.server = v
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|g| (g["id"].as_str().unwrap_or("").to_string(), sauber(g["name"].as_str().unwrap_or(""), 40)))
                .filter(|(id, _)| !id.is_empty())
                .collect();
            self.server_stand = Some(Instant::now());
        }
        let mut out = Vec::new();
        for (gid, gname) in self.server.clone() {
            // Ein Server, der gerade nicht antwortet, soll die anderen nicht aufhalten
            let Ok(v) = api.get(token, &format!("/guilds/{gid}/channels")).await else {
                continue;
            };
            for c in v.as_array().cloned().unwrap_or_default() {
                let art = c["type"].as_i64().unwrap_or(-1);
                // Textkanäle (0) und Ankündigungen (5)
                if art == 0 || art == 5 {
                    out.push(Kanal {
                        id: c["id"].as_str().unwrap_or("").into(),
                        name: sauber(c["name"].as_str().unwrap_or(""), 40),
                        server: gname.clone(),
                        letzte: zahl(&c["last_message_id"]),
                    });
                }
            }
        }
        Ok(out)
    }

    /// Was seit dem letzten Aufruf geschrieben wurde (von Menschen; Bots zählen nicht).
    /// Der erste Aufruf merkt sich nur den Stand und meldet nichts.
    pub async fn neues(&mut self, api: &dyn DiscordApi, token: &str) -> Result<Vec<Neu>, ToolError> {
        let kanaele = self.kanaele(api, token).await?;
        let erst = !self.bereit;
        self.bereit = true;
        let mut out = Vec::new();
        for k in kanaele {
            let Some(alt) = self.gesehen.get(&k.id).copied() else {
                // Erstes Nachsehen oder neuer Kanal: nur den Stand merken
                self.gesehen.insert(k.id, k.letzte);
                continue;
            };
            if erst || k.letzte <= alt {
                continue;
            }
            let mut stand = k.letzte;
            // Kein Leserecht in diesem Kanal? Dann still weiter (der Stand rückt trotzdem vor).
            if let Ok(v) = api.get(token, &format!("/channels/{}/messages?after={alt}&limit=10", k.id)).await {
                let mut neu: Vec<Value> = v.as_array().cloned().unwrap_or_default();
                neu.sort_by_key(|m| zahl(&m["id"]));
                for m in neu {
                    let id = zahl(&m["id"]);
                    stand = stand.max(id);
                    if id <= alt || m["author"]["bot"] == true {
                        continue;
                    }
                    out.push(Neu { wer: autor(&m), kanal: k.name.clone(), server: k.server.clone() });
                }
            }
            self.gesehen.insert(k.id, stand);
        }
        Ok(out)
    }
}

/// Was Nova dazu sagt, und die kurze Zeile fürs Display („Max · #allgemein“).
pub fn ansage(neu: &[Neu]) -> (String, String) {
    let mut wer: Vec<&str> = Vec::new();
    for n in neu {
        if !wer.contains(&n.wer.as_str()) {
            wer.push(&n.wer);
        }
    }
    let satz = match wer.len() {
        0 => "Auf Discord gibt es etwas Neues.".to_string(),
        1 => format!("{} hat auf Discord geschrieben.", wer[0]),
        2 => format!("{} und {} haben auf Discord geschrieben.", wer[0], wer[1]),
        n => format!("{} und {} andere haben auf Discord geschrieben.", wer[0], n - 1),
    };
    let mut orte: Vec<String> = Vec::new();
    for n in neu {
        let o = format!("#{}", n.kanal);
        if !orte.contains(&o) {
            orte.push(o);
        }
    }
    let kurz = match (wer.len(), orte.len()) {
        (0, _) => "Discord".to_string(),
        (1, 1) => format!("{} · {}", wer[0], orte[0]),
        (1, _) => format!("{} · {} Kanäle", wer[0], orte.len()),
        (n, 1) => format!("{} Leute · {}", n, orte[0]),
        (n, o) => format!("{n} Leute · {o} Kanäle"),
    };
    (format!("{satz} Soll ich Discord öffnen?"), kurz)
}

/// Die letzten Nachrichten der zuletzt aktiven Kanäle, fürs Display der Brille.
/// → `{"kanaele":[{"server","name","nachrichten":[{"wer","zeit","text"}]}]}` (älteste Nachricht zuerst)
pub async fn ansicht(api: &dyn DiscordApi, token: &str) -> Result<Value, ToolError> {
    let mut w = Wacht::default();
    let mut kanaele = w.kanaele(api, token).await?;
    if w.server.is_empty() {
        return Err(ToolError::new("Novas Discord-Bot ist noch auf keinem Server. Lade ihn zuerst auf deinen Server ein."));
    }
    kanaele.retain(|k| k.letzte > 0);
    kanaele.sort_by(|a, b| b.letzte.cmp(&a.letzte));
    let mut out = Vec::new();
    let mut gesperrt = 0;
    for k in kanaele.into_iter().take(MAX_KANAELE * 2) {
        if out.len() >= MAX_KANAELE {
            break;
        }
        let v = match api.get(token, &format!("/channels/{}/messages?limit={MAX_NACHRICHTEN}", k.id)).await {
            Ok(v) => v,
            Err(_) => {
                gesperrt += 1;
                continue;
            }
        };
        let mut liste: Vec<Value> = v.as_array().cloned().unwrap_or_default();
        liste.sort_by_key(|m| zahl(&m["id"]));
        let nachrichten: Vec<Value> = liste
            .iter()
            .map(|m| json!({"wer": autor(m), "zeit": uhrzeit(m), "text": inhalt(m)}))
            .collect();
        if nachrichten.is_empty() {
            continue;
        }
        out.push(json!({"server": k.server, "name": k.name, "nachrichten": nachrichten}));
    }
    if out.is_empty() {
        return Err(ToolError::new(if gesperrt > 0 {
            "Der Discord-Bot darf in keinem Kanal lesen. Gib ihm auf deinem Server das Recht, Nachrichten zu lesen."
        } else {
            "Auf den Servern von Novas Discord-Bot steht noch keine Nachricht."
        }));
    }
    Ok(json!({"kanaele": out}))
}

/// Antwort auf Novas Frage „Soll ich Discord öffnen?“: ja, nein, oder etwas ganz anderes (None).
pub fn ja_nein(text: &str) -> Option<bool> {
    let t: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let w: Vec<&str> = t.split_whitespace().collect();
    if w.is_empty() || w.len() > 6 {
        return None;
    }
    const NEIN: [&str; 7] = ["nein", "nee", "nö", "ne", "lass", "no", "nope"];
    const JA: [&str; 15] = ["ja", "jo", "joa", "jap", "jep", "jup", "klar", "gerne", "gern", "bitte", "okay", "ok", "yes", "sicher", "unbedingt"];
    // Kurz und klar, sonst ist es eine andere Bitte („Mach das Licht an“ ist kein Ja)
    let kurz = w.len() <= 3;
    if NEIN.contains(&w[0]) || (kurz && w.iter().any(|x| ["nicht", "später", "gleich"].contains(x))) {
        return Some(false);
    }
    if JA.contains(&w[0]) || (kurz && w.iter().any(|x| ["öffne", "öffnen", "aufmachen", "zeig", "zeigen", "auf"].contains(x))) {
        return Some(true);
    }
    None
}

/// Will er Discord auf der Brille sehen? („Öffne Discord“, „Zeig mir Discord“, „Was gibt es Neues auf Discord?“)
/// Schreiben und Schicken gehört nicht dazu, das macht Nova selbst (mit Rückfrage).
pub fn will_discord(text: &str) -> bool {
    let t = text.to_lowercase();
    // So schreibt die Spracherkennung „Discord“ auch
    if !["discord", "diskord", "discort", "diskort", "dis cord"].iter().any(|d| t.contains(d)) {
        return false;
    }
    const NICHT: [&str; 12] = ["schreib", "schick", "sende", "antworte", "sag ", "poste", "lösch", "lies", "vorlesen", "schließ", "zumach", "beende"];
    if NICHT.iter().any(|n| t.contains(n)) {
        return false;
    }
    const ZEICHEN: [&str; 14] = [
        "öffne", "öffnen", "aufmachen", "mach", "zeig", "anzeigen", "was gibt", "neues", "neue nachricht", "was ist los", "was steht", "schau", "check", "sehen",
    ];
    ZEICHEN.iter().any(|z| t.contains(z)) || t.split_whitespace().count() <= 2
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// Ein Discord zum Anfassen: ein Server mit „allgemein“ (10), „clips“ (13) und „geheim“ (11, ohne Leserecht).
    #[derive(Default)]
    pub(crate) struct Falsch {
        pub nachrichten: Mutex<Vec<Value>>,
        pub abrufe: Mutex<Vec<String>>,
    }

    impl Falsch {
        pub(crate) fn schreibe(&self, id: u64, wer: &str, text: &str, bot: bool) {
            self.schreibe_in("10", id, wer, text, bot);
        }

        pub(crate) fn schreibe_in(&self, kanal: &str, id: u64, wer: &str, text: &str, bot: bool) {
            self.nachrichten.lock().unwrap().push(json!({
                "kanal": kanal,
                "id": id.to_string(), "content": text, "timestamp": chrono::Utc::now().to_rfc3339(),
                "author": {"username": wer, "bot": bot}, "mentions": [{"id": "77", "username": "varo"}],
            }));
        }
    }

    #[async_trait]
    impl DiscordApi for Falsch {
        async fn get(&self, _t: &str, path: &str) -> Result<Value, ToolError> {
            self.abrufe.lock().unwrap().push(path.to_string());
            let alle = self.nachrichten.lock().unwrap().clone();
            let letzte = |kanal: &str| alle.iter().filter(|m| m["kanal"] == kanal).map(|m| zahl(&m["id"])).max().map(|l| l.to_string());
            if path == "/users/@me/guilds" {
                return Ok(json!([{"id": "1", "name": "Mein Server"}]));
            }
            if path == "/guilds/1/channels" {
                return Ok(json!([
                    {"id": "10", "type": 0, "name": "allgemein", "last_message_id": letzte("10")},
                    {"id": "13", "type": 0, "name": "clips", "last_message_id": letzte("13")},
                    {"id": "11", "type": 0, "name": "geheim", "last_message_id": "5"},
                    {"id": "12", "type": 2, "name": "Sprachkanal"},
                ]));
            }
            for kanal in ["10", "13"] {
                if let Some(rest) = path.strip_prefix(&format!("/channels/{kanal}/messages?")) {
                    let teil = |name: &str| rest.split('&').find_map(|p| p.strip_prefix(name)).and_then(|a| a.parse::<u64>().ok());
                    // Discord liefert die neueste zuerst, höchstens „limit“ Stück
                    let mut l: Vec<Value> = alle.into_iter().filter(|m| m["kanal"] == kanal && zahl(&m["id"]) > teil("after=").unwrap_or(0)).collect();
                    l.sort_by_key(|m| std::cmp::Reverse(zahl(&m["id"])));
                    l.truncate(teil("limit=").unwrap_or(50) as usize);
                    return Ok(Value::Array(l));
                }
            }
            Err(ToolError::new("Der Bot hat dafür keine Berechtigung"))
        }

        async fn post(&self, _t: &str, _p: &str, _b: Value) -> Result<Value, ToolError> {
            Err(ToolError::new("Hier wird nichts geschrieben"))
        }
    }

    #[tokio::test]
    async fn meldet_nur_neues_von_menschen() {
        let d = Falsch::default();
        d.schreibe(100, "Max", "alt", false);
        let mut w = Wacht::default();
        // Erstes Nachsehen: nur merken
        assert!(w.neues(&d, "t").await.unwrap().is_empty());
        assert!(w.neues(&d, "t").await.unwrap().is_empty());
        d.schreibe(101, "Max", "Kommst du heute?", false);
        d.schreibe(102, "MusikBot", "Spiele jetzt …", true);
        d.schreibe(103, "Lena", "Ich bin dabei", false);
        let neu = w.neues(&d, "t").await.unwrap();
        assert_eq!(neu.iter().map(|n| n.wer.as_str()).collect::<Vec<_>>(), ["Max", "Lena"]);
        assert_eq!(neu[0].kanal, "allgemein");
        assert_eq!(neu[0].server, "Mein Server");
        // Nichts doppelt, und ohne Neues wird kein Kanal gelesen
        let vorher = d.abrufe.lock().unwrap().len();
        assert!(w.neues(&d, "t").await.unwrap().is_empty());
        assert_eq!(d.abrufe.lock().unwrap().len(), vorher + 1, "nur die Kanal-Liste, keine Nachrichten");
        // Die Brille war zu: von vorn, ohne Altes zu melden
        d.schreibe(104, "Max", "verpasst", false);
        w.vergessen();
        assert!(w.neues(&d, "t").await.unwrap().is_empty());
        d.schreibe(105, "Max", "neu", false);
        assert_eq!(w.neues(&d, "t").await.unwrap().len(), 1);
    }

    #[test]
    fn ansage_nennt_die_leute() {
        let n = |wer: &str, kanal: &str| Neu { wer: wer.into(), kanal: kanal.into(), server: "S".into() };
        assert_eq!(
            ansage(&[n("Max", "allgemein"), n("Max", "allgemein")]),
            ("Max hat auf Discord geschrieben. Soll ich Discord öffnen?".to_string(), "Max · #allgemein".to_string())
        );
        assert_eq!(ansage(&[n("Max", "a"), n("Lena", "b")]).0, "Max und Lena haben auf Discord geschrieben. Soll ich Discord öffnen?");
        let (satz, kurz) = ansage(&[n("Max", "a"), n("Lena", "a"), n("Tom", "b")]);
        assert_eq!(satz, "Max und 2 andere haben auf Discord geschrieben. Soll ich Discord öffnen?");
        assert_eq!(kurz, "3 Leute · 2 Kanäle");
    }

    #[tokio::test]
    async fn ansicht_zeigt_lesbare_kanaele() {
        let d = Falsch::default();
        d.schreibe(100, "Max", "Hallo <@77>,\nkommst du?", false);
        d.schreibe(101, "Lena\u{7}", "", false);
        let v = ansicht(&d, "t").await.unwrap();
        let k = v["kanaele"].as_array().unwrap();
        // „geheim“ darf der Bot nicht lesen: fehlt, ohne dass alles scheitert
        assert_eq!(k.len(), 1);
        assert_eq!(k[0]["name"], "allgemein");
        assert_eq!(k[0]["server"], "Mein Server");
        let n = k[0]["nachrichten"].as_array().unwrap();
        assert_eq!(n[0]["wer"], "Max");
        assert_eq!(n[0]["text"], "Hallo @varo, kommst du?");
        assert_eq!(n[0]["zeit"].as_str().unwrap().len(), 5);
        assert_eq!(n[1]["wer"], "Lena");
        assert!(n[1]["text"].as_str().unwrap().contains("Message Content"));
    }

    #[test]
    fn versteht_ja_nein_und_die_bitte() {
        for ja in ["Ja.", "Ja, bitte!", "Klar", "Jo mach auf", "Öffne Discord", "Okay", "zeig mal"] {
            assert_eq!(ja_nein(ja), Some(true), "{ja}");
        }
        for nein in ["Nein.", "Nee, später", "Jetzt nicht", "Nö", "Lass mal"] {
            assert_eq!(ja_nein(nein), Some(false), "{nein}");
        }
        for anders in ["Wie wird das Wetter morgen?", "", "Hey Nova", "Mach das Licht an", "Zeig mir das Wetter morgen", "Ja also ich wollte eigentlich etwas ganz anderes wissen"] {
            assert_eq!(ja_nein(anders), None, "{anders}");
        }
        for ja in ["Öffne Discord", "zeig mir Discord", "Was gibt es Neues auf Discord?", "Discord", "mach mal Diskord auf"] {
            assert!(will_discord(ja), "{ja}");
        }
        for nein in ["Schreib auf Discord, dass ich komme", "Lies mir Discord vor", "Öffne Spotify", "Schließ Discord", "Was ist Discord eigentlich für eine Firma gewesen"] {
            assert!(!will_discord(nein), "{nein}");
        }
    }
}
