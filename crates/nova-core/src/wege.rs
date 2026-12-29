//! Gelernte Wege: Hat Nova eine Aufgabe an seinem PC in mehreren Schritten geschafft, merkt er sich den Weg
//! (Programm öffnen, Knöpfe über ihren Namen, tippen, Tasten). Beim nächsten ähnlichen Wunsch bekommt das
//! Live-Modell diese Wege mitgeliefert und kann sie in EINEM Zug abfahren, statt nach jedem Schritt neu zu überlegen.
//!
//! Gemerkt werden nur Wege, die sich wiederholen lassen: Schritte über Namen und Tastatur. Klicks auf Koordinaten
//! gehören nicht dazu (die stimmen nur für das Bild von damals), Zeichnungen auch nicht (die sollen jedes Mal neu sein).

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::Path;

const DATEI: &str = "wege.json";
/// So viele Wege hebt Nova auf (die neuesten zuerst).
const HOECHSTENS: usize = 24;
const MAX_SCHRITTE: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Weg {
    /// Sein Wunsch, wie er ihn gesagt hat (ohne „Hey Nova“)
    pub wunsch: String,
    /// Die Schritte im Format von `pc_folge`
    pub schritte: Vec<Value>,
    /// Unix-Sekunden: wann zuletzt geklappt
    pub wann: i64,
    /// Wie oft schon geklappt
    pub mal: u32,
}

/// Zwei Wünsche gelten als derselbe, wenn sie ohne Satzzeichen, Groß/klein und Füllwörter gleich sind.
pub fn schluessel(wunsch: &str) -> String {
    const FUELL: [&str; 14] = ["bitte", "mal", "mir", "kurz", "jetzt", "doch", "eben", "einmal", "gerade", "grad", "schnell", "nova", "hey", "und"];
    wunsch
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !FUELL.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Einen Schritt auf das Nötige kürzen. None = dieser Schritt lässt sich nicht wiederholen.
fn sauber(s: &Value) -> Option<Value> {
    let was = s.get("was")?.as_str()?.trim().to_lowercase();
    let text = |k: &str, max: usize| s.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(|t| t.chars().take(max).collect::<String>());
    let mut m = Map::new();
    match was.as_str() {
        "oeffnen" | "öffnen" => {
            m.insert("was".into(), json!("oeffnen"));
            m.insert("name".into(), json!(text("name", 60)?));
        }
        "url" => {
            m.insert("was".into(), json!("url"));
            m.insert("url".into(), json!(text("url", 300)?));
        }
        "element" => {
            m.insert("was".into(), json!("element"));
            let name = text("name", 60).or_else(|| text("element", 60))?;
            // Nummern gelten nur für die Liste von damals
            if name.chars().all(|c| c.is_ascii_digit() || c == '[' || c == ']') {
                return None;
            }
            m.insert("name".into(), json!(name));
            if let Some(t) = text("text", 160) {
                m.insert("text".into(), json!(t));
            }
        }
        "tippen" => {
            m.insert("was".into(), json!("tippen"));
            m.insert("text".into(), json!(text("text", 160)?));
            if s.get("enter").and_then(Value::as_bool) == Some(true) {
                m.insert("enter".into(), json!(true));
            }
        }
        "taste" => {
            m.insert("was".into(), json!("taste"));
            m.insert("taste".into(), json!(text("taste", 40)?));
            if let Some(n) = s.get("anzahl").and_then(Value::as_u64).filter(|n| *n > 1) {
                m.insert("anzahl".into(), json!(n.min(20)));
            }
        }
        "scrollen" => {
            // nur ohne Stelle (sonst hängt es am Bild von damals)
            if s.get("x").is_some_and(|v| !v.is_null()) || s.get("y").is_some_and(|v| !v.is_null()) {
                return None;
            }
            m.insert("was".into(), json!("scrollen"));
            m.insert("richtung".into(), json!(text("richtung", 12).unwrap_or_else(|| "runter".into())));
            if let Some(n) = s.get("menge").and_then(Value::as_u64) {
                m.insert("menge".into(), json!(n.min(30)));
            }
        }
        "warten" => {
            m.insert("was".into(), json!("warten"));
            m.insert("sekunden".into(), json!(s.get("sekunden").and_then(Value::as_f64).unwrap_or(0.5).clamp(0.1, 3.0)));
        }
        _ => return None,
    }
    Some(Value::Object(m))
}

/// Die Schritte prüfen und kürzen. None = dieser Weg wird nicht gemerkt (zu kurz, zu lang, nicht wiederholbar,
/// oder es steht einer seiner gespeicherten Schlüssel darin).
pub fn pruefen(schritte: &[Value], geheim: &[String]) -> Option<Vec<Value>> {
    if schritte.len() < 2 || schritte.len() > MAX_SCHRITTE {
        return None;
    }
    let sauber: Vec<Value> = schritte.iter().map(sauber).collect::<Option<_>>()?;
    let alles = serde_json::to_string(&sauber).unwrap_or_default();
    if geheim.iter().any(|g| g.len() >= 6 && alles.contains(g.as_str())) {
        return None;
    }
    // Nur „warten“ und Tasten sind kein Weg
    sauber.iter().any(|s| matches!(s["was"].as_str(), Some("oeffnen" | "url" | "element" | "tippen"))).then_some(sauber)
}

pub fn laden(ordner: &Path) -> Vec<Weg> {
    std::fs::read_to_string(ordner.join(DATEI)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn speichern(ordner: &Path, wege: &[Weg]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(wege).map_err(|e| e.to_string())?;
    std::fs::write(ordner.join(DATEI), text).map_err(|e| format!("Konnte die gelernten Wege nicht speichern: {e}"))
}

/// Einen Weg merken, der gerade geklappt hat. true = gemerkt. Derselbe Wunsch ersetzt den alten Weg.
pub fn merken(ordner: &Path, wunsch: &str, schritte: &[Value], geheim: &[String], jetzt: i64) -> Result<bool, String> {
    let wunsch: String = wunsch.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
    let key = schluessel(&wunsch);
    if key.split(' ').count() < 2 {
        return Ok(false);
    }
    let Some(schritte) = pruefen(schritte, geheim) else { return Ok(false) };
    let mut wege = laden(ordner);
    let mal = wege.iter().find(|w| schluessel(&w.wunsch) == key).map(|w| w.mal).unwrap_or(0) + 1;
    wege.retain(|w| schluessel(&w.wunsch) != key);
    wege.insert(0, Weg { wunsch, schritte, wann: jetzt, mal });
    wege.truncate(HOECHSTENS);
    speichern(ordner, &wege)?;
    Ok(true)
}

/// Alles vergessen. Gibt zurück, wie viele Wege es waren.
pub fn vergessen(ordner: &Path) -> usize {
    let n = laden(ordner).len();
    let _ = std::fs::remove_file(ordner.join(DATEI));
    n
}

/// Die Wege als Text für das Live-Modell: ein Weg pro Zeile, die neuesten zuerst, höchstens `zeichen` lang.
pub fn als_text(wege: &[Weg], zeichen: usize) -> String {
    let mut zeilen: Vec<String> = Vec::new();
    let mut laenge = 0;
    for w in wege {
        let z = format!("• „{}“ → {}", w.wunsch, serde_json::to_string(&w.schritte).unwrap_or_default());
        if laenge + z.len() > zeichen {
            break;
        }
        laenge += z.len() + 1;
        zeilen.push(z);
    }
    zeilen.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nova-wege-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn steam() -> Vec<Value> {
        vec![
            json!({"was": "oeffnen", "name": "Steam"}),
            json!({"was": "element", "name": "BIBLIOTHEK"}),
            json!({"was": "element", "name": "Suche", "text": "Trackmania", "x": 5}),
        ]
    }

    #[test]
    fn wunsch_schluessel_ignoriert_fuellwoerter() {
        assert_eq!(schluessel("Hey Nova, such mir bitte mal Trackmania in Steam!"), "such trackmania in steam");
        assert_eq!(schluessel("such Trackmania in Steam"), schluessel("Such trackmania   in steam."));
        assert_ne!(schluessel("such Trackmania in Steam"), schluessel("such Rocket League in Steam"));
    }

    #[test]
    fn nur_wiederholbare_wege_werden_gemerkt() {
        let g = vec!["sk-GEHEIMER-SCHLUESSEL".to_string()];
        let s = pruefen(&steam(), &g).unwrap();
        assert_eq!(s[2], json!({"was": "element", "name": "Suche", "text": "Trackmania"}), "nur die nötigen Felder");
        assert!(pruefen(&steam()[..1], &g).is_none(), "ein Schritt ist kein Weg");
        assert!(pruefen(&[json!({"was": "oeffnen", "name": "Paint"}), json!({"was": "klick", "x": 500, "y": 500})], &g).is_none(), "Klick auf eine Stelle");
        assert!(pruefen(&[json!({"was": "oeffnen", "name": "Paint"}), json!({"was": "zeichnen", "striche": "0,0 9,9"})], &g).is_none(), "Zeichnungen nie");
        assert!(pruefen(&[json!({"was": "oeffnen", "name": "Steam"}), json!({"was": "element", "name": "7"})], &g).is_none(), "Nummern gelten nur damals");
        assert!(pruefen(&[json!({"was": "oeffnen", "name": "Chrome"}), json!({"was": "tippen", "text": "mein sk-GEHEIMER-SCHLUESSEL"})], &g).is_none(), "nie Schlüssel");
        assert!(pruefen(&[json!({"was": "taste", "taste": "win"}), json!({"was": "warten", "sekunden": 1})], &g).is_none(), "nur Tasten und Warten");
        assert!(pruefen(&[json!({"was": "scrollen", "richtung": "runter", "x": 1, "y": 2}), json!({"was": "tippen", "text": "a"})], &g).is_none());
        let viele: Vec<Value> = (0..13).map(|_| json!({"was": "tippen", "text": "a"})).collect();
        assert!(pruefen(&viele, &g).is_none(), "zu lang");
        let ok = pruefen(&[json!({"was": "taste", "taste": "ctrl+k"}), json!({"was": "tippen", "text": "xVaRoXBot", "enter": true}), json!({"was": "tippen", "text": "Hallo", "enter": true})], &g).unwrap();
        assert_eq!(ok.len(), 3);
        assert_eq!(ok[1], json!({"was": "tippen", "text": "xVaRoXBot", "enter": true}));
    }

    #[test]
    fn merken_ersetzt_denselben_wunsch_und_haelt_die_neuesten() {
        let d = ordner("merken");
        assert_eq!(merken(&d, "such Trackmania in Steam", &steam(), &[], 100), Ok(true));
        assert_eq!(merken(&d, "Hey Nova, such bitte Trackmania in Steam!", &steam(), &[], 200), Ok(true));
        let w = laden(&d);
        assert_eq!(w.len(), 1, "derselbe Wunsch nur einmal");
        assert_eq!((w[0].mal, w[0].wann), (2, 200));
        assert_eq!(merken(&d, "Steam", &steam(), &[], 300), Ok(false), "ein Wort ist kein Wunsch");
        assert_eq!(merken(&d, "mal ein Haus", &[json!({"was": "klick", "x": 1, "y": 1}), json!({"was": "klick", "x": 2, "y": 2})], &[], 300), Ok(false));
        for i in 0..30 {
            merken(&d, &format!("öffne Seite Nummer {i}"), &[json!({"was": "url", "url": "https://example.com"}), json!({"was": "tippen", "text": format!("{i}")})], &[], 1000 + i).unwrap();
        }
        let w = laden(&d);
        assert_eq!(w.len(), 24);
        assert_eq!(w[0].wunsch, "öffne Seite Nummer 29", "neueste zuerst");
        let t = als_text(&w, 400);
        assert!(t.starts_with("• „öffne Seite Nummer 29“ → [{"), "{t}");
        assert!(t.len() <= 400 && t.lines().count() >= 2 && t.lines().count() < 24);
        assert_eq!(vergessen(&d), 24);
        assert!(laden(&d).is_empty());
        assert_eq!(als_text(&[], 400), "");
        let _ = std::fs::remove_dir_all(&d);
    }
}
