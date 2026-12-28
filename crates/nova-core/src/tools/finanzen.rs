//! Novas Zugang zu seinen Finanzen: liest und schreibt denselben Speicher wie das Finanz-Cockpit (`cockpit.rs`).
//! Alles bleibt auf seinem PC. Zahlen werden nie geschätzt: Fehlt etwas, sagt Nova das.

use super::{arg_str, tool, Plugin, ToolError};
use crate::cockpit;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

pub struct FinanzenPlugin {
    pub dir: PathBuf,
    /// Wird nach jeder Änderung gerufen, damit ein offenes Cockpit-Fenster sofort neu lädt
    pub geaendert: Arc<dyn Fn() + Send + Sync>,
}

fn euro(x: f64) -> String {
    let s = format!("{:.2}", x.abs()).replace('.', ",");
    format!("{}{s} €", if x < 0.0 { "−" } else { "" })
}

fn betrag(v: &Value) -> f64 {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.replace(',', ".").parse().ok())).unwrap_or(0.0)
}

/// Kategorie finden: Kennung („abos“) oder ein Stück vom Namen („Streaming“). Unbekannt = sonstiges.
fn kategorie(stand: &Value, wunsch: &str) -> String {
    let w = wunsch.trim().to_lowercase();
    if w.is_empty() {
        return "sonstiges".into();
    }
    let eigene = stand["settings"]["main"]["cats"].as_array().cloned().unwrap_or_default();
    let standard = [
        ("miete", "wohnen nebenkosten miete strom"),
        ("lebensmittel", "lebensmittel essen supermarkt restaurant"),
        ("transport", "transport auto tanken benzin bus zug"),
        ("versicherung", "versicherungen versicherung"),
        ("handy", "handy internet"),
        ("schulden", "schulden rückzahlung rate"),
        ("abos", "ki discord streaming fiverr abo abos netflix spotify"),
        ("shopping", "shopping freizeit sport kleidung"),
        ("sonstiges", "sonstiges"),
        ("invest", "investieren etf sparplan"),
    ];
    for c in &eigene {
        let (id, name) = (c["id"].as_str().unwrap_or(""), c["name"].as_str().unwrap_or("").to_lowercase());
        if !id.is_empty() && (id == w || name.contains(&w)) {
            return id.to_string();
        }
    }
    standard.iter().find(|(id, worte)| *id == w || worte.split(' ').any(|x| x == w || (w.len() >= 4 && x.starts_with(&w)))).map(|(id, _)| id.to_string()).unwrap_or_else(|| "sonstiges".into())
}

fn kat_name(stand: &Value, id: &str) -> String {
    stand["settings"]["main"]["cats"]
        .as_array()
        .and_then(|a| a.iter().find(|c| c["id"] == id))
        .and_then(|c| c["name"].as_str())
        .unwrap_or(id)
        .to_string()
}

/// Buchungen eines Monats („2026-12“), neueste zuerst: (Kennung, Daten).
fn buchungen(stand: &Value, monat: &str) -> Vec<(String, Value)> {
    let mut l: Vec<(String, Value)> = stand["expenses"]
        .as_object()
        .map(|m| m.iter().filter(|(_, e)| e["date"].as_str().is_some_and(|d| d.starts_with(monat))).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    l.sort_by(|a, b| b.1["date"].as_str().cmp(&a.1["date"].as_str()));
    l
}

/// Kurzer, ehrlicher Überblick über einen Monat.
pub fn zusammenfassen(stand: &Value, auswertung: Option<&Value>, monat: &str, jetzt: chrono::DateTime<chrono::Utc>) -> String {
    let b = buchungen(stand, monat);
    let lohn = stand["income"].as_object().and_then(|m| m.values().find(|i| i["month"] == monat)).map(|i| betrag(&i["net"]));
    if b.is_empty() && lohn.is_none() && auswertung.is_none() {
        return format!("Für {monat} steht noch nichts im Finanz-Cockpit. Öffne es einmal („öffne mein Finanz-Cockpit“) oder sag mir eine Ausgabe.");
    }
    let mut out = vec![format!("Finanzen {monat} (aus seinem Cockpit, keine Schätzung):")];
    match lohn {
        Some(l) => out.push(format!("Lohn netto: {}", euro(l))),
        None => out.push("Lohn für diesen Monat ist noch nicht eingetragen.".into()),
    }
    let mut je: BTreeMap<String, f64> = BTreeMap::new();
    let (mut aus, mut ein) = (0.0, 0.0);
    for (_, e) in &b {
        let x = betrag(&e["amount"]);
        if e["type"] == "in" {
            ein += x;
        } else {
            aus += x;
            *je.entry(e["cat"].as_str().unwrap_or("sonstiges").to_string()).or_default() += x;
        }
    }
    out.push(format!("Ausgaben: {} in {} Buchungen{}", euro(aus), b.len(), if ein > 0.0 { format!(", Eingänge: {}", euro(ein)) } else { String::new() }));
    if let Some(l) = lohn {
        out.push(format!("Übrig vom Lohn: {}", euro(l + ein - aus)));
    }
    let mut sortiert: Vec<(&String, &f64)> = je.iter().collect();
    sortiert.sort_by(|a, b| b.1.total_cmp(a.1));
    let budgets = &stand["settings"]["main"]["budgets"];
    for (cat, summe) in sortiert.iter().take(8) {
        let budget = betrag(&budgets[cat.as_str()]);
        let zusatz = if budget > 0.0 {
            if **summe > budget {
                format!(" (Budget {} – um {} ÜBERZOGEN)", euro(budget), euro(**summe - budget))
            } else {
                format!(" (Budget {}, noch {})", euro(budget), euro(budget - **summe))
            }
        } else {
            String::new()
        };
        out.push(format!("- {}: {}{zusatz}", kat_name(stand, cat), euro(**summe)));
    }
    let offen = stand["trades"].as_object().map(|m| m.values().filter(|t| t["exit"].is_null()).count()).unwrap_or(0);
    if offen > 0 {
        out.push(format!("Offene Positionen/Sparpläne: {offen}"));
    }
    if let Some(a) = auswertung.filter(|a| a["auswertung"]["monat"] == monat) {
        let alt = a["erstellt"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|t| jetzt.signed_duration_since(t).num_hours());
        out.push("--- Einschätzung aus dem Cockpit (vom Cockpit selbst berechnet) ---".into());
        if let Some(h) = alt.filter(|h| *h >= 3) {
            out.push(format!("ACHTUNG: Diese Einschätzung ist {h} Stunden alt (Cockpit war länger nicht offen). Die Buchungen oben sind aktuell."));
        }
        if let Some(t) = a["auswertung"]["status"]["t"].as_str() {
            out.push(t.to_string());
        }
        for r in a["auswertung"]["rat"].as_array().into_iter().flatten().take(4) {
            if let Some(t) = r["t"].as_str() {
                out.push(format!("- {t}"));
            }
        }
    }
    out.join("\n")
}

impl FinanzenPlugin {
    fn stand(&self) -> Result<Value, ToolError> {
        cockpit::lesen(&self.dir).map_err(ToolError::new)
    }

    fn monat(args: &Value) -> String {
        arg_str(args, "monat").map(str::trim).filter(|m| m.len() == 7 && m.as_bytes()[4] == b'-').map(str::to_string).unwrap_or_else(|| chrono::Local::now().format("%Y-%m").to_string())
    }
}

impl Plugin for FinanzenPlugin {
    fn name(&self) -> &str {
        "finanzen"
    }

    fn tools(&self) -> Vec<Value> {
        let monat = json!({"type": "string", "description": "Monat als JJJJ-MM (Standard: dieser Monat)"});
        vec![
            tool(
                "finanzen",
                "Sein echter Finanz-Stand aus dem Cockpit: Lohn, Ausgaben je Kategorie, Budgets, was übrig ist. IMMER nehmen, wenn es \
                 um sein Geld geht – nie aus dem Gedächtnis oder geschätzt antworten.",
                json!({"monat": monat}),
                &[],
            ),
            tool(
                "ausgabe_eintragen",
                "Trägt eine Ausgabe (oder einen Eingang) ins Finanz-Cockpit ein, wenn er sie nennt („hab 12 Euro für Pizza ausgegeben“).",
                json!({
                    "betrag": {"type": "number", "description": "in Euro"},
                    "kategorie": {"type": "string", "description": "z. B. lebensmittel, abos, shopping, transport, sonstiges"},
                    "notiz": {"type": "string"},
                    "art": {"type": "string", "enum": ["ausgabe", "eingang"]},
                    "datum": {"type": "string", "description": "JJJJ-MM-TT (Standard: heute)"}
                }),
                &["betrag"],
            ),
            tool("finanz_buchungen", "Listet die Buchungen eines Monats mit Kennung (für buchung_aendern).", json!({"monat": monat}), &[]),
            tool(
                "buchung_aendern",
                "Ändert oder löscht eine Buchung (id aus finanz_buchungen). Löschen NUR nach seinem ausdrücklichen Ja.",
                json!({
                    "id": {"type": "string"},
                    "betrag": {"type": "number"},
                    "kategorie": {"type": "string"},
                    "notiz": {"type": "string"},
                    "loeschen": {"type": "boolean"}
                }),
                &["id"],
            ),
            tool(
                "lohn_eintragen",
                "Trägt seinen Lohn für einen Monat ein (netto, optional brutto). Nur wenn er die Zahl selbst nennt.",
                json!({"monat": monat, "netto": {"type": "number"}, "brutto": {"type": "number"}}),
                &["netto"],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        match tool {
            "finanzen" => {
                let a = cockpit::auswertung(&self.dir).ok();
                Ok(zusammenfassen(&self.stand()?, a.as_ref(), &Self::monat(args), chrono::Utc::now()))
            }
            "ausgabe_eintragen" => {
                let x = args.get("betrag").map(betrag).unwrap_or(0.0);
                if !(x > 0.0 && x < 1_000_000.0) {
                    return Err(ToolError::new("Welcher Betrag? (in Euro, größer als 0)"));
                }
                let stand = self.stand()?;
                let cat = kategorie(&stand, arg_str(args, "kategorie").unwrap_or(""));
                let eingang = arg_str(args, "art") == Some("eingang");
                let datum = arg_str(args, "datum").filter(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()).map(str::to_string).unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
                let notiz = arg_str(args, "notiz").unwrap_or("").trim().to_string();
                let daten = json!({
                    "amount": (x * 100.0).round() / 100.0, "date": datum, "cat": cat, "type": if eingang { "in" } else { "out" },
                    "note": notiz, "createdAt": chrono::Utc::now().to_rfc3339(), "src": "nova"
                });
                cockpit::schreiben(&self.dir, "add", "expenses", &daten).map_err(ToolError::new)?;
                (self.geaendert)();
                Ok(format!(
                    "Im Finanz-Cockpit eingetragen: {} {} ({}{}). Ist sofort im Cockpit sichtbar.",
                    if eingang { "Eingang" } else { "Ausgabe" },
                    euro(x),
                    kat_name(&stand, &cat),
                    if notiz.is_empty() { String::new() } else { format!(", „{notiz}“") }
                ))
            }
            "finanz_buchungen" => {
                let monat = Self::monat(args);
                let stand = self.stand()?;
                let b = buchungen(&stand, &monat);
                if b.is_empty() {
                    return Ok(format!("Für {monat} gibt es keine Buchungen im Cockpit."));
                }
                let mut out = vec![format!("Buchungen {monat} ({}):", b.len())];
                for (id, e) in b.iter().take(60) {
                    out.push(format!(
                        "{} · {} · {}{} · {} · id {id}",
                        e["date"].as_str().unwrap_or("?"),
                        euro(betrag(&e["amount"])),
                        if e["type"] == "in" { "Eingang · " } else { "" },
                        kat_name(&stand, e["cat"].as_str().unwrap_or("sonstiges")),
                        e["note"].as_str().unwrap_or("")
                    ));
                }
                Ok(out.join("\n"))
            }
            "buchung_aendern" => {
                let id = arg_str(args, "id").unwrap_or("").trim();
                let stand = self.stand()?;
                if stand["expenses"].get(id).is_none() {
                    return Err(ToolError::new("Diese Buchung gibt es nicht – erst finanz_buchungen aufrufen."));
                }
                let pfad = format!("expenses/{id}");
                if args.get("loeschen").and_then(Value::as_bool).unwrap_or(false) {
                    cockpit::schreiben(&self.dir, "delete", &pfad, &Value::Null).map_err(ToolError::new)?;
                    (self.geaendert)();
                    return Ok("Buchung gelöscht.".into());
                }
                let mut neu = serde_json::Map::new();
                if let Some(x) = args.get("betrag").map(betrag).filter(|x| *x > 0.0) {
                    neu.insert("amount".into(), json!((x * 100.0).round() / 100.0));
                }
                if let Some(k) = arg_str(args, "kategorie").filter(|k| !k.trim().is_empty()) {
                    neu.insert("cat".into(), json!(kategorie(&stand, k)));
                }
                if let Some(n) = arg_str(args, "notiz") {
                    neu.insert("note".into(), json!(n.trim()));
                }
                if neu.is_empty() {
                    return Err(ToolError::new("Nichts zu ändern angegeben."));
                }
                let was: Vec<String> = neu.keys().cloned().collect();
                cockpit::schreiben(&self.dir, "update", &pfad, &Value::Object(neu)).map_err(ToolError::new)?;
                (self.geaendert)();
                Ok(format!("Buchung geändert: {}.", was.join(", ")))
            }
            "lohn_eintragen" => {
                let netto = args.get("netto").map(betrag).unwrap_or(0.0);
                if !(netto > 0.0 && netto < 1_000_000.0) {
                    return Err(ToolError::new("Wie viel netto?"));
                }
                let monat = Self::monat(args);
                let stand = self.stand()?;
                let vorhanden = stand["income"].as_object().and_then(|m| m.iter().find(|(_, i)| i["month"] == monat.as_str()).map(|(k, _)| k.clone()));
                let mut daten = json!({"month": monat, "net": netto, "createdAt": chrono::Utc::now().to_rfc3339(), "src": "nova"});
                if let Some(b) = args.get("brutto").map(betrag).filter(|b| *b > 0.0) {
                    daten["gross"] = json!(b);
                }
                match vorhanden {
                    Some(id) => cockpit::schreiben(&self.dir, "update", &format!("income/{id}"), &daten),
                    None => cockpit::schreiben(&self.dir, "add", "income", &daten),
                }
                .map_err(ToolError::new)?;
                (self.geaendert)();
                Ok(format!("Lohn {monat}: {} netto im Cockpit eingetragen.", euro(netto)))
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }

    fn context(&self) -> String {
        "Finanzen: Sein Finanz-Cockpit läuft in Nova, die Zahlen liegen nur auf seinem PC. Geldfragen immer mit dem Werkzeug \
         finanzen beantworten (nie schätzen); nennt er eine Ausgabe, mit ausgabe_eintragen eintragen."
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn plugin(name: &str) -> (FinanzenPlugin, Arc<AtomicUsize>) {
        let dir = std::env::temp_dir().join(format!("nova-finanzen-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let n = Arc::new(AtomicUsize::new(0));
        let m = n.clone();
        (FinanzenPlugin { dir, geaendert: Arc::new(move || { m.fetch_add(1, Ordering::SeqCst); }) }, n)
    }

    #[test]
    fn eintragen_lesen_aendern() {
        let (p, n) = plugin("fluss");
        let monat = chrono::Local::now().format("%Y-%m").to_string();
        assert!(p.handle("finanzen", &json!({})).unwrap().contains("steht noch nichts"));
        assert!(p.handle("ausgabe_eintragen", &json!({"betrag": 0})).is_err());
        let t = p.handle("ausgabe_eintragen", &json!({"betrag": 12.5, "kategorie": "Essen", "notiz": "Pizza"})).unwrap();
        assert!(t.contains("12,50 €") && t.contains("Pizza"));
        p.handle("ausgabe_eintragen", &json!({"betrag": "9,99", "kategorie": "spotify"})).unwrap();
        p.handle("lohn_eintragen", &json!({"netto": 1600})).unwrap();
        p.handle("lohn_eintragen", &json!({"netto": 1650, "brutto": 2100})).unwrap(); // ersetzt, kein zweiter Eintrag
        assert_eq!(n.load(Ordering::SeqCst), 4);
        let stand = cockpit::lesen(&p.dir).unwrap();
        assert_eq!(stand["income"].as_object().unwrap().len(), 1);
        let s = p.handle("finanzen", &json!({})).unwrap();
        assert!(s.contains("Lohn netto: 1650,00 €") && s.contains("Ausgaben: 22,49 € in 2 Buchungen") && s.contains("Übrig vom Lohn: 1627,51 €"), "{s}");
        assert!(s.contains("- lebensmittel: 12,50 €") && s.contains("- abos: 9,99 €"));
        let liste = p.handle("finanz_buchungen", &json!({"monat": monat})).unwrap();
        let id = liste.lines().find(|l| l.contains("Pizza")).unwrap().rsplit("id ").next().unwrap().to_string();
        assert!(p.handle("buchung_aendern", &json!({"id": "nix"})).unwrap_err().0.contains("gibt es nicht"));
        assert!(p.handle("buchung_aendern", &json!({"id": id})).unwrap_err().0.contains("Nichts zu ändern"));
        p.handle("buchung_aendern", &json!({"id": id, "betrag": 14})).unwrap();
        assert!(p.handle("finanzen", &json!({})).unwrap().contains("23,99 €"));
        p.handle("buchung_aendern", &json!({"id": id, "loeschen": true})).unwrap();
        assert!(p.handle("finanzen", &json!({})).unwrap().contains("9,99 € in 1 Buchungen"));
        assert!(p.handle("finanz_buchungen", &json!({"monat": "2020-01"})).unwrap().contains("keine Buchungen"));
    }

    #[test]
    fn budget_und_alte_einschaetzung() {
        let stand = json!({
            "settings": {"main": {"budgets": {"abos": 20, "shopping": 100}, "cats": [{"id": "abos", "name": "KI & Streaming"}]}},
            "income": {"i": {"month": "2026-12", "net": 1000}},
            "expenses": {"a": {"amount": 35, "cat": "abos", "date": "2026-12-03", "type": "out"}, "b": {"amount": 40, "cat": "shopping", "date": "2026-12-05"},
                         "c": {"amount": 50, "cat": "abos", "date": "2026-11-05"}, "d": {"amount": 10, "date": "2026-12-06", "type": "in"}},
            "trades": {"t": {"exit": null}, "u": {"exit": 12}}
        });
        let jetzt = chrono::DateTime::parse_from_rfc3339("2026-12-28T18:00:00Z").unwrap().with_timezone(&chrono::Utc);
        let a = json!({"erstellt": "2026-12-28T10:00:00Z", "auswertung": {"monat": "2026-12", "status": {"t": "Du liegst gut."}, "rat": [{"t": "Abos prüfen"}]}});
        let s = zusammenfassen(&stand, Some(&a), "2026-12", jetzt);
        assert!(s.contains("KI & Streaming: 35,00 € (Budget 20,00 € – um 15,00 € ÜBERZOGEN)"), "{s}");
        assert!(s.contains("shopping: 40,00 € (Budget 100,00 €, noch 60,00 €)"));
        assert!(s.contains("Eingänge: 10,00 €") && s.contains("Übrig vom Lohn: 935,00 €") && s.contains("Offene Positionen/Sparpläne: 1"));
        assert!(s.contains("8 Stunden alt") && s.contains("Du liegst gut.") && s.contains("- Abos prüfen"));
        // Einschätzung eines anderen Monats wird nicht untergemischt
        assert!(!zusammenfassen(&stand, Some(&a), "2026-11", jetzt).contains("Du liegst gut."));
        assert_eq!(kategorie(&stand, "streaming"), "abos");
        assert_eq!(kategorie(&stand, "tanken"), "transport");
        assert_eq!(kategorie(&stand, "quatsch"), "sonstiges");
    }
}
