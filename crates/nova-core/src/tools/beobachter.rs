//! Aufgaben-Beobachter (nach dem Prinzip von „Task Observer“): Nova notiert bei der Arbeit, was schiefging, wo er
//! korrigiert wurde oder was besser ginge – nur Verallgemeinerbares, ohne Doppelte. Einmal pro Woche schlägt er
//! eine kurze Durchsicht vor und setzt die Verbesserungen dann um (Verhalten, Fähigkeiten, Skills).

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use crate::memory::Memory;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const KEY: &str = "_beobachtungen";
const REVIEW_KEY: &str = "_beobachtungen_durchsicht";
const REVIEW_DAYS: i64 = 7;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    pub id: i64,
    pub titel: String,
    pub problem: String,
    pub verbesserung: String,
    #[serde(default)]
    pub bereich: String,
    pub datum: String,
    /// offen | erledigt | verworfen
    pub status: String,
    #[serde(default)]
    pub ergebnis: String,
    /// Wie oft das schon vorkam
    #[serde(default = "one")]
    pub mal: u32,
}

fn one() -> u32 {
    1
}

pub struct BeobachterPlugin {
    pub memory: Memory,
}

impl BeobachterPlugin {
    fn load(&self) -> Vec<Observation> {
        self.memory
            .get_profile(KEY)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self, all: &[Observation]) -> Result<(), ToolError> {
        self.memory
            .set_profile(KEY, &serde_json::to_string(all).unwrap_or_default())
            .map_err(ToolError::from)
    }

    fn today() -> chrono::NaiveDate {
        chrono::Local::now().date_naive()
    }
}

fn words(s: &str) -> std::collections::BTreeSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(String::from)
        .collect()
}

/// Gleiche Beobachtung schon offen? (ähnlicher Titel)
fn similar(a: &str, b: &str) -> bool {
    let (wa, wb) = (words(a), words(b));
    if wa.is_empty() || wb.is_empty() {
        return a.trim().eq_ignore_ascii_case(b.trim());
    }
    let common = wa.intersection(&wb).count();
    common * 2 >= wa.len().min(wb.len()) + 1
}

#[async_trait::async_trait]
impl Plugin for BeobachterPlugin {
    fn name(&self) -> &str {
        "beobachter"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "beobachtung_notieren",
                "Hält still fest, was du aus einer Aufgabe lernen kannst: er hat dich korrigiert, ein Ablauf ging \
                 schief oder war umständlich, eine Regel hat nicht gegriffen, du hast einen besseren Weg gefunden, \
                 oder eine wiederkehrende Aufgabe verdient eine eigene Fähigkeit. Nur was auch künftig gilt (keine \
                 Einzelfälle, nichts schon Gespeichertes). Nicht erwähnen, einfach weitermachen.",
                json!({
                    "titel": {"type": "string", "description": "kurz, z. B. \"Discord-Nachricht ging an falschen Chat\""},
                    "problem": {"type": "string"},
                    "verbesserung": {"type": "string", "description": "konkreter Vorschlag (Regel, Fähigkeit, Skill …)"},
                    "bereich": {"type": "string", "description": "z. B. discord, kalender, pc, handy, stimme"}
                }),
                &["titel", "problem", "verbesserung"],
            ),
            tool(
                "beobachtungen_anzeigen",
                "Zeigt die offenen Beobachtungen (für die Durchsicht mit ihm).",
                json!({"alle": {"type": "boolean"}}),
                &[],
            ),
            tool(
                "beobachtung_erledigen",
                "Schließt eine Beobachtung nach der Durchsicht: status erledigt (umgesetzt, z. B. mit \
                 verhalten_anpassen oder faehigkeit_erstellen) oder verworfen. ergebnis = was du getan hast.",
                json!({
                    "id": {"type": "integer"},
                    "status": {"type": "string", "enum": ["erledigt", "verworfen"]},
                    "ergebnis": {"type": "string"}
                }),
                &["id", "status"],
            ),
        ]
    }

    fn handle(&self, name: &str, args: &Value) -> Result<String, ToolError> {
        let mut all = self.load();
        match name {
            "beobachtung_notieren" => {
                let titel = arg_str(args, "titel").ok_or_else(|| ToolError::new("titel fehlt"))?.to_string();
                let problem = arg_str(args, "problem").unwrap_or("").to_string();
                let verbesserung = arg_str(args, "verbesserung").unwrap_or("").to_string();
                if let Some(o) = all.iter_mut().find(|o| o.status == "offen" && similar(&o.titel, &titel)) {
                    // Wiederholung: bestehende Notiz ergänzen statt neu anlegen
                    o.mal += 1;
                    if !problem.is_empty() && !o.problem.contains(&problem) {
                        o.problem = format!("{} | {problem}", o.problem);
                    }
                    if !verbesserung.is_empty() && !o.verbesserung.contains(&verbesserung) {
                        o.verbesserung = format!("{} | {verbesserung}", o.verbesserung);
                    }
                    let (id, mal) = (o.id, o.mal);
                    self.save(&all)?;
                    let hint = if mal >= 2 {
                        " Das passiert wiederholt: schlag eine feste Absicherung vor (eigene Fähigkeit oder klare Regel), nicht nur eine Umformulierung."
                    } else {
                        ""
                    };
                    return Ok(format!("Ergänzt (#{id}, {mal}. Mal).{hint}"));
                }
                let id = all.iter().map(|o| o.id).max().unwrap_or(0) + 1;
                all.push(Observation {
                    id,
                    titel,
                    problem,
                    verbesserung,
                    bereich: arg_str(args, "bereich").unwrap_or("").to_string(),
                    datum: Self::today().to_string(),
                    status: "offen".into(),
                    ergebnis: String::new(),
                    mal: 1,
                });
                // Erledigtes nicht ewig aufheben
                if all.len() > 200 {
                    let drop = all.iter().position(|o| o.status != "offen").unwrap_or(0);
                    all.remove(drop);
                }
                self.save(&all)?;
                Ok(format!("Notiert (#{id})."))
            }
            "beobachtungen_anzeigen" => {
                let alle = args["alle"] == true;
                let list: Vec<String> = all
                    .iter()
                    .filter(|o| alle || o.status == "offen")
                    .map(|o| {
                        format!(
                            "#{} [{}] {} ({}x, {}): {} -> Vorschlag: {}{}",
                            o.id,
                            o.status,
                            o.titel,
                            o.mal,
                            o.datum,
                            o.problem,
                            o.verbesserung,
                            if o.ergebnis.is_empty() { String::new() } else { format!(" -> {}", o.ergebnis) }
                        )
                    })
                    .collect();
                // Wer anschaut, hat durchgesehen
                self.memory.set_profile(REVIEW_KEY, &Self::today().to_string()).ok();
                Ok(if list.is_empty() { "Keine offenen Beobachtungen.".into() } else { list.join("\n") })
            }
            "beobachtung_erledigen" => {
                let id = arg_i64(args, "id").ok_or_else(|| ToolError::new("id fehlt"))?;
                let o = all.iter_mut().find(|o| o.id == id).ok_or_else(|| ToolError::new("Unbekannte Nummer."))?;
                o.status = arg_str(args, "status").unwrap_or("erledigt").to_string();
                o.ergebnis = arg_str(args, "ergebnis").unwrap_or("").to_string();
                self.save(&all)?;
                Ok("Erledigt.".into())
            }
            _ => Err(ToolError::new(format!("Unbekanntes Werkzeug: {name}"))),
        }
    }

    fn context(&self) -> String {
        let open = self.load().into_iter().filter(|o| o.status == "offen").count();
        if open == 0 {
            return String::new();
        }
        let last = self
            .memory
            .get_profile(REVIEW_KEY)
            .and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok());
        let due = last.is_none_or(|d| (Self::today() - d).num_days() >= REVIEW_DAYS);
        if due {
            format!(
                "Du hast {open} offene Beobachtungen zum Verbessern. Die wöchentliche Durchsicht ist fällig: Biete sie \
                 ihm einmal kurz an, wenn es passt (nicht mitten in einer Aufgabe). Dann beobachtungen_anzeigen, \
                 Vorschläge kurz nennen, nach seinem Ja umsetzen und beobachtung_erledigen."
            )
        } else {
            format!("Offene Beobachtungen: {open} (Durchsicht nicht fällig).")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn notes_dedupes_and_reviews() {
        let p = BeobachterPlugin { memory: Memory::new(Db::in_memory().unwrap()) };
        assert!(p.context().is_empty());
        let r = p
            .handle("beobachtung_notieren", &json!({"titel": "Discord Nachricht falscher Chat", "problem": "a", "verbesserung": "b"}))
            .unwrap();
        assert!(r.contains("#1"));
        let r = p
            .handle("beobachtung_notieren", &json!({"titel": "Discord-Nachricht im falschen Chat gelandet", "problem": "c", "verbesserung": "d"}))
            .unwrap();
        assert!(r.contains("2. Mal") && r.contains("feste Absicherung"));
        assert!(p.context().contains("fällig"));
        let list = p.handle("beobachtungen_anzeigen", &json!({})).unwrap();
        assert!(list.contains("a | c"));
        assert!(p.context().contains("nicht fällig"));
        p.handle("beobachtung_erledigen", &json!({"id": 1, "status": "erledigt", "ergebnis": "Regel ergänzt"})).unwrap();
        assert!(p.context().is_empty());
    }
}
