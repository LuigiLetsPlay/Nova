//! Hintergrund-Aufträge: Dinge, die er Nova vorher aufträgt und die Nova selbstständig erledigt, sobald er nicht am
//! PC ist (Leerlauf: keine Maus und keine Tastatur seit ein paar Minuten).
//!
//! Ablauf: Er sagt z. B. „Wenn ich weg bin, räum meine Downloads auf“ → `auftrag_merken`. Der Taktgeber im
//! Programm fragt alle 20 Sekunden, wie lange er schon nichts mehr gemacht hat ([`leerlauf_sekunden`]). Ist er lange
//! genug weg, holt er den ältesten offenen Auftrag ([`naechster`]) und lässt das Gehirn ihn abarbeiten. Kommt er
//! zurück (Maus/Tastatur), wird abgebrochen und der Auftrag beim nächsten Mal weitergemacht – wie bei Skydive, das
//! man mit einer Mausbewegung unterbricht. Was erledigt wurde, erzählt Nova ihm, wenn er wieder da ist.

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use crate::memory::Memory;
use chrono::{Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

const KEY: &str = "_auftraege";
/// So viele Versuche bekommt ein Auftrag, bevor Nova ihn als „klappt nicht“ ablegt.
const MAX_VERSUCHE: u32 = 3;
/// Erledigte Aufträge, die zum Nachlesen aufgehoben werden.
const MAX_ERLEDIGT: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Auftrag {
    pub id: i64,
    pub text: String,
    pub erstellt: String,
    /// offen | erledigt | fehlgeschlagen
    pub status: String,
    /// "" = einmal, "taeglich" = jeden Tag wieder (frühestens 20 Stunden nach dem letzten Mal)
    pub wiederholen: String,
    pub versuche: u32,
    pub ergebnis: String,
    pub zuletzt: String,
    /// Schon an ihn gemeldet?
    pub gemeldet: bool,
}

fn jetzt() -> NaiveDateTime {
    Local::now().naive_local()
}

fn zeit(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

fn lese_zeit(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").ok()
}

pub fn alle(memory: &Memory) -> Vec<Auftrag> {
    memory.get_profile(KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn speichern(memory: &Memory, list: &[Auftrag]) -> Result<(), ToolError> {
    memory
        .set_profile(KEY, &serde_json::to_string(list).unwrap_or_default())
        .map_err(|e| ToolError::new(e.to_string()))
}

/// Ist der Auftrag jetzt dran?
fn faellig(a: &Auftrag, now: NaiveDateTime) -> bool {
    match a.status.as_str() {
        "offen" => true,
        "erledigt" if a.wiederholen == "taeglich" => lese_zeit(&a.zuletzt)
            .map(|t| now - t >= chrono::Duration::hours(20))
            .unwrap_or(true),
        _ => false,
    }
}

/// Der nächste Auftrag, der erledigt werden soll (ältester zuerst).
pub fn naechster(memory: &Memory) -> Option<Auftrag> {
    let now = jetzt();
    alle(memory).into_iter().find(|a| faellig(a, now))
}

/// Ergebnis eines Laufs eintragen. `fertig = false` heißt: abgebrochen (er kam zurück) oder fehlgeschlagen.
pub fn eintragen(memory: &Memory, id: i64, fertig: bool, unterbrochen: bool, ergebnis: &str) {
    let mut list = alle(memory);
    if let Some(a) = list.iter_mut().find(|a| a.id == id) {
        a.zuletzt = zeit(jetzt());
        a.ergebnis = ergebnis.chars().take(600).collect();
        if fertig {
            a.status = "erledigt".into();
            a.versuche = 0;
            a.gemeldet = false;
        } else if !unterbrochen {
            a.versuche += 1;
            if a.versuche >= MAX_VERSUCHE {
                a.status = "fehlgeschlagen".into();
                a.gemeldet = false;
            }
        }
    }
    // Alte erledigte Einmal-Aufträge nicht ewig aufheben
    let erledigt: Vec<i64> = list
        .iter()
        .filter(|a| a.status == "erledigt" && a.wiederholen.is_empty() && a.gemeldet)
        .map(|a| a.id)
        .collect();
    if erledigt.len() > MAX_ERLEDIGT {
        let weg = &erledigt[..erledigt.len() - MAX_ERLEDIGT];
        list.retain(|a| !weg.contains(&a.id));
    }
    let _ = speichern(memory, &list);
}

/// Was er noch nicht erfahren hat (erledigt oder klappt nicht). Markiert sie als gemeldet.
pub fn neuigkeiten(memory: &Memory) -> Vec<Auftrag> {
    let mut list = alle(memory);
    let mut neu = Vec::new();
    for a in list.iter_mut() {
        if !a.gemeldet && (a.status == "erledigt" || a.status == "fehlgeschlagen") && !a.zuletzt.is_empty() {
            a.gemeldet = true;
            neu.push(a.clone());
        }
    }
    if !neu.is_empty() {
        let _ = speichern(memory, &list);
    }
    neu
}

/// Ein Satz für ihn, wenn er zurück ist.
pub fn bericht(neu: &[Auftrag]) -> Option<String> {
    if neu.is_empty() {
        return None;
    }
    let teile: Vec<String> = neu
        .iter()
        .map(|a| {
            let e = a.ergebnis.trim().trim_end_matches('.');
            match (a.status.as_str(), e.is_empty()) {
                ("erledigt", true) => format!("„{}“ ist erledigt", a.text),
                ("erledigt", false) => format!("„{}“: {e}", a.text),
                (_, true) => format!("„{}“ hat nicht geklappt", a.text),
                (_, false) => format!("„{}“ hat nicht geklappt ({e})", a.text),
            }
        })
        .collect();
    Some(format!("Während du weg warst: {}.", teile.join(". ")))
}

/// Die Anweisung, mit der das Gehirn einen Auftrag abarbeitet.
pub fn anweisung(a: &Auftrag, name: &str, weg_minuten: u64) -> String {
    format!(
        "[Hintergrund-Auftrag, nicht live gesprochen] {name} ist seit {weg_minuten} Minuten nicht am PC. Er hat dir \
         vorher aufgetragen: „{text}“.\n\
         Erledige das jetzt selbstständig und vollständig, ohne Rückfragen. Arbeite zügig wie ein Profi: erst kurz \
         ansehen (desktop_sehen/fenster_elemente), dann alle Schritte gebündelt ausführen. Bevorzuge Hintergrund-\
         Werkzeuge; Maus und Tastatur darfst du nehmen, weil er nicht da ist – bewegt er sie, wirst du sofort \
         unterbrochen und machst später weiter.\n\
         Grenzen: Nichts endgültig löschen (nur Papierkorb), kein Geld ausgeben, nichts kaufen, keine Nachrichten an \
         andere schicken – außer der Auftrag verlangt genau das ausdrücklich. Ist etwas unklar oder heikel, lass \
         diesen Teil weg und sag es im Ergebnis.\n\
         Antworte am Ende mit genau einer Zeile: ERLEDIGT: <was du getan hast, ein Satz> oder \
         NICHT_ERLEDIGT: <warum, ein Satz>.",
        text = a.text
    )
}

/// Wertet die Schlusszeile aus: (fertig, Ergebnis-Satz).
pub fn auswerten(antwort: &str) -> (bool, String) {
    let t = antwort.trim();
    for zeile in t.lines().rev() {
        let z = zeile.trim();
        if let Some(r) = z.strip_prefix("ERLEDIGT:") {
            return (true, r.trim().to_string());
        }
        if let Some(r) = z.strip_prefix("NICHT_ERLEDIGT:") {
            return (false, r.trim().to_string());
        }
    }
    // Ohne Schlusszeile zählt eine Antwort als erledigt, wenn sie nicht nach Fehler klingt
    let low = t.to_lowercase();
    let schlecht = t.is_empty() || ["fehler", "nicht geklappt", "konnte nicht", "geht nicht"].iter().any(|w| low.contains(w));
    (!schlecht, t.lines().last().unwrap_or("").chars().take(300).collect())
}

// ---------------------------------------------------------------------------------------------------------------
// Leerlauf: wie lange schon keine Maus/Tastatur? Das Programm (Windows) setzt die Messung beim Start.
// ---------------------------------------------------------------------------------------------------------------

static LEERLAUF: OnceLock<fn() -> Option<u64>> = OnceLock::new();

pub fn setze_leerlauf_messung(f: fn() -> Option<u64>) {
    let _ = LEERLAUF.set(f);
}

/// Sekunden seit der letzten Maus- oder Tastatureingabe (None = unbekannt, z. B. nicht Windows).
pub fn leerlauf_sekunden() -> Option<u64> {
    LEERLAUF.get().and_then(|f| f())
}

pub struct AuftraegePlugin {
    pub memory: Memory,
}

fn liste_text(list: &[Auftrag]) -> String {
    let offen: Vec<String> = list
        .iter()
        .filter(|a| a.status == "offen" || (a.wiederholen == "taeglich" && a.status == "erledigt"))
        .map(|a| {
            format!(
                "#{} {}{}",
                a.id,
                a.text,
                if a.wiederholen == "taeglich" { " (täglich)" } else { "" }
            )
        })
        .collect();
    let fertig: Vec<String> = list
        .iter()
        .filter(|a| a.status != "offen" && a.wiederholen.is_empty())
        .rev()
        .take(5)
        .map(|a| format!("#{} {} – {}: {}", a.id, a.text, a.status, a.ergebnis))
        .collect();
    let mut out = String::new();
    if offen.is_empty() {
        out.push_str("Keine offenen Hintergrund-Aufträge.");
    } else {
        out.push_str(&format!("Offen (erledige ich, wenn er weg ist):\n{}", offen.join("\n")));
    }
    if !fertig.is_empty() {
        out.push_str(&format!("\nZuletzt:\n{}", fertig.join("\n")));
    }
    out
}

impl Plugin for AuftraegePlugin {
    fn name(&self) -> &str {
        "auftraege"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "auftrag_merken",
                "Merkt sich einen Hintergrund-Auftrag, den du selbstständig erledigst, sobald er nicht am PC ist \
                 (keine Maus/Tastatur seit ein paar Minuten). Benutze es, wenn er sagt „wenn ich weg bin …“, \
                 „mach das im Hintergrund“, „wenn ich nichts mache …“, „erledige das später für mich“. Schreib den \
                 Auftrag so konkret auf, dass du ihn später ohne Rückfrage erledigen kannst.",
                json!({
                    "text": {"type": "string", "description": "Was genau zu tun ist"},
                    "taeglich": {"type": "boolean", "description": "true = jeden Tag wieder (z. B. Downloads aufräumen)"}
                }),
                &["text"],
            ),
            tool(
                "auftraege_zeigen",
                "Zeigt seine Hintergrund-Aufträge (offen und zuletzt erledigt).",
                json!({}),
                &[],
            ),
            tool(
                "auftrag_loeschen",
                "Streicht einen Hintergrund-Auftrag (Nummer oder Teil des Textes).",
                json!({"id": {"type": "integer"}, "text": {"type": "string"}}),
                &[],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        let mut list = alle(&self.memory);
        match tool {
            "auftrag_merken" => {
                let text: String = arg_str(args, "text").unwrap_or("").chars().take(500).collect();
                if text.is_empty() {
                    return Err(ToolError::new("text fehlt"));
                }
                if list.iter().any(|a| a.status == "offen" && a.text.eq_ignore_ascii_case(&text)) {
                    return Ok("Den Auftrag habe ich schon.".into());
                }
                let id = list.iter().map(|a| a.id).max().unwrap_or(0) + 1;
                let taeglich = args.get("taeglich").and_then(Value::as_bool).unwrap_or(false);
                list.push(Auftrag {
                    id,
                    text: text.clone(),
                    erstellt: zeit(jetzt()),
                    status: "offen".into(),
                    wiederholen: if taeglich { "taeglich".into() } else { String::new() },
                    gemeldet: true,
                    ..Auftrag::default()
                });
                speichern(&self.memory, &list)?;
                Ok(format!(
                    "Gemerkt als Auftrag #{id}. Ich erledige ihn, sobald er ein paar Minuten nicht am PC ist{}. Sag ihm das in \
                     einem kurzen Satz.",
                    if taeglich { ", und dann jeden Tag wieder" } else { "" }
                ))
            }
            "auftraege_zeigen" => Ok(liste_text(&list)),
            "auftrag_loeschen" => {
                let before = list.len();
                if let Some(id) = arg_i64(args, "id") {
                    list.retain(|a| a.id != id);
                } else if let Some(t) = arg_str(args, "text").map(str::to_lowercase) {
                    list.retain(|a| !a.text.to_lowercase().contains(&t));
                } else {
                    return Err(ToolError::new("id oder text angeben"));
                }
                if list.len() == before {
                    return Err(ToolError::new("Diesen Auftrag gibt es nicht."));
                }
                speichern(&self.memory, &list)?;
                Ok("Gestrichen.".into())
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }

    fn context(&self) -> String {
        let list = alle(&self.memory);
        let offen: Vec<String> = list.iter().filter(|a| a.status == "offen").map(|a| format!("#{} {}", a.id, a.text)).collect();
        if offen.is_empty() {
            return String::new();
        }
        format!("Offene Hintergrund-Aufträge (erledigst du, wenn er weg ist): {}", offen.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn mem() -> Memory {
        Memory::new(Db::in_memory().unwrap())
    }

    #[test]
    fn auftrag_lebenslauf() {
        let m = mem();
        let p = AuftraegePlugin { memory: m.clone() };
        p.handle("auftrag_merken", &json!({"text": "Downloads aufräumen"})).unwrap();
        p.handle("auftrag_merken", &json!({"text": "Steam-Spiele updaten", "taeglich": true})).unwrap();
        assert!(p.context().contains("Downloads"));
        let a = naechster(&m).unwrap();
        assert_eq!(a.text, "Downloads aufräumen");
        // Er kommt zurück: unterbrochen, kein Fehlversuch
        eintragen(&m, a.id, false, true, "");
        assert_eq!(naechster(&m).unwrap().id, a.id);
        assert_eq!(alle(&m)[0].versuche, 0);
        eintragen(&m, a.id, true, false, "12 Dateien in den Papierkorb");
        // Danach ist der tägliche dran
        assert_eq!(naechster(&m).unwrap().text, "Steam-Spiele updaten");
        let b = naechster(&m).unwrap();
        eintragen(&m, b.id, true, false, "alles aktuell");
        // Täglich: heute nicht nochmal
        assert!(naechster(&m).is_none());
        let neu = neuigkeiten(&m);
        assert_eq!(neu.len(), 2);
        assert!(bericht(&neu).unwrap().contains("12 Dateien"));
        assert!(neuigkeiten(&m).is_empty());
        assert!(p.handle("auftraege_zeigen", &json!({})).unwrap().contains("täglich"));
        p.handle("auftrag_loeschen", &json!({"text": "steam"})).unwrap();
        assert_eq!(alle(&m).len(), 1);
    }

    #[test]
    fn fehlversuche_enden_irgendwann() {
        let m = mem();
        let p = AuftraegePlugin { memory: m.clone() };
        p.handle("auftrag_merken", &json!({"text": "X"})).unwrap();
        for _ in 0..MAX_VERSUCHE {
            let a = naechster(&m).unwrap();
            eintragen(&m, a.id, false, false, "ging nicht");
        }
        assert!(naechster(&m).is_none());
        assert!(bericht(&neuigkeiten(&m)).unwrap().contains("nicht geklappt"));
    }

    #[test]
    fn schlusszeile_wird_gelesen() {
        assert_eq!(auswerten("bla\nERLEDIGT: 3 Ordner sortiert"), (true, "3 Ordner sortiert".into()));
        assert_eq!(auswerten("NICHT_ERLEDIGT: Steam ist nicht installiert").0, false);
        assert!(!auswerten("").0);
    }
}
