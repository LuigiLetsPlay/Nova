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

/// Der Monat davor („2026-12“ → „2026-11“).
fn vormonat(monat: &str) -> String {
    let (j, m) = (monat.get(..4).and_then(|x| x.parse::<i32>().ok()).unwrap_or(2000), monat.get(5..7).and_then(|x| x.parse::<u32>().ok()).unwrap_or(1));
    if m <= 1 { format!("{:04}-12", j - 1) } else { format!("{j:04}-{:02}", m - 1) }
}

/// Woran man eine Buchung wiedererkennt: Notiz (klein, ohne Zahlen), sonst Kategorie + Betrag.
fn merkmal(e: &Value) -> String {
    let n: String = e["note"].as_str().unwrap_or("").to_lowercase().chars().filter(|c| c.is_alphabetic() || *c == ' ').collect();
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    if n.chars().count() >= 3 { n } else { format!("{}|{:.2}", e["cat"].as_str().unwrap_or("sonstiges"), betrag(&e["amount"])) }
}

fn tag(e: &Value) -> u32 {
    e["date"].as_str().and_then(|d| d.get(8..10)).and_then(|d| d.parse().ok()).unwrap_or(0)
}

/// Was in diesem Monat fehlt oder komisch aussieht – NUR aus seinen echten Buchungen berechnet, nichts geschätzt.
/// Jeder Punkt ist ein kurzer Satz, den Nova ihm sagen kann, damit er es nachkontrolliert. `heute` = JJJJ-MM-TT.
pub fn auffaelligkeiten(stand: &Value, monat: &str, heute: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = buchungen(stand, monat);
    let aus: Vec<&Value> = b.iter().map(|(_, e)| e).filter(|e| e["type"] != "in").collect();
    let laufend = heute.starts_with(monat);
    let heute_tag: u32 = if laufend { heute.get(8..10).and_then(|d| d.parse().ok()).unwrap_or(31) } else { 31 };
    // 1. Doppelt eingetragen? Gleicher Tag, gleicher Betrag, gleiche Kategorie
    let mut gesehen: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for e in &aus {
        let k = (e["date"].as_str().unwrap_or("").to_string(), format!("{:.2}", betrag(&e["amount"])), e["cat"].as_str().unwrap_or("sonstiges").to_string());
        *gesehen.entry(k).or_default() += 1;
    }
    for ((datum, summe, cat), n) in gesehen.iter().filter(|(_, n)| **n >= 2).take(2) {
        out.push(format!("{}× {} € bei {} am {datum} – vielleicht doppelt eingetragen?", n, summe.replace('.', ","), kat_name(stand, cat)));
    }
    // 2. Was die letzten zwei Monate jeden Monat kam (Miete, Abos …), fehlt diesmal – und der übliche Tag ist vorbei
    let (v1, v2) = (vormonat(monat), vormonat(&vormonat(monat)));
    let (b1, b2) = (buchungen(stand, &v1), buchungen(stand, &v2));
    let jetzt: std::collections::BTreeSet<String> = aus.iter().map(|e| merkmal(e)).collect();
    let jetzt_cat: std::collections::BTreeSet<String> = aus.iter().map(|e| e["cat"].as_str().unwrap_or("").to_string()).collect();
    let mut fehlend = 0;
    for (_, e) in b1.iter().filter(|(_, e)| e["type"] != "in") {
        let m = merkmal(e);
        let auch_davor = b2.iter().any(|(_, x)| x["type"] != "in" && merkmal(x) == m);
        let faellig = tag(e).max(1) + 3 <= heute_tag;
        // Nur mit eigener Notiz eindeutig; ohne Notiz reicht es, wenn die Kategorie diesen Monat ganz fehlt
        let ohne_notiz = m.contains('|');
        if auch_davor && faellig && !jetzt.contains(&m) && (!ohne_notiz || !jetzt_cat.contains(e["cat"].as_str().unwrap_or(""))) && fehlend < 3 {
            let name = e["note"].as_str().filter(|n| !n.trim().is_empty()).map(|n| format!("„{}“", n.trim())).unwrap_or_else(|| kat_name(stand, e["cat"].as_str().unwrap_or("")));
            out.push(format!("{name} ({} €) war in {v2} und {v1} da, für {monat} steht es noch nicht drin – fehlt das?", format!("{:.2}", betrag(&e["amount"])).replace('.', ",")));
            fehlend += 1;
        }
    }
    // 3. Ungewöhnlich hoch: mehr als dreimal so viel wie sonst in dieser Kategorie (und über 50 €)
    let mut frueher: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (_, e) in b1.iter().chain(b2.iter()).chain(buchungen(stand, &vormonat(&v2)).iter()).filter(|(_, e)| e["type"] != "in") {
        frueher.entry(e["cat"].as_str().unwrap_or("sonstiges").to_string()).or_default().push(betrag(&e["amount"]));
    }
    let mut hoch = 0;
    for e in &aus {
        let x = betrag(&e["amount"]);
        let cat = e["cat"].as_str().unwrap_or("sonstiges");
        if let Some(l) = frueher.get(cat).filter(|l| l.len() >= 3) {
            let mut l = l.clone();
            l.sort_by(f64::total_cmp);
            let mitte = l[l.len() / 2];
            if x > 50.0 && mitte > 0.0 && x > mitte * 3.0 && hoch < 2 {
                let notiz = e["note"].as_str().filter(|n| !n.trim().is_empty()).map(|n| format!(" („{}“)", n.trim())).unwrap_or_default();
                out.push(format!("{} € bei {}{notiz} am {} – sonst sind es dort eher {} €. Stimmt der Betrag?", format!("{x:.2}").replace('.', ","), kat_name(stand, cat), e["date"].as_str().unwrap_or("?"), format!("{mitte:.0}")));
                hoch += 1;
            }
        }
    }
    // 4. Datum in der Zukunft (Tippfehler?)
    if let Some(e) = aus.iter().find(|e| laufend && e["date"].as_str().is_some_and(|d| d > heute)) {
        out.push(format!("Eine Buchung über {} € hat das Datum {} – das liegt in der Zukunft, Tippfehler?", format!("{:.2}", betrag(&e["amount"])).replace('.', ","), e["date"].as_str().unwrap_or("?")));
    }
    // 5. Größere Beträge ohne Kategorie
    let ohne: Vec<&&Value> = aus.iter().filter(|e| e["cat"].as_str().unwrap_or("sonstiges") == "sonstiges" && betrag(&e["amount"]) >= 100.0).collect();
    if !ohne.is_empty() {
        out.push(format!("{} größere Ausgabe(n) stehen unter „Sonstiges“ – soll ich sie einer Kategorie zuordnen?", ohne.len()));
    }
    // 6. Lohn fehlt, obwohl der Monat schon weit ist (und es früher einen gab)
    let lohn_da = |m: &str| stand["income"].as_object().is_some_and(|x| x.values().any(|i| i["month"] == m));
    if !lohn_da(monat) && lohn_da(&v1) && heute_tag >= 10 {
        out.push(format!("Der Lohn für {monat} ist noch nicht eingetragen."));
    }
    out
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
    let heute = jetzt.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string();
    let auff = auffaelligkeiten(stand, monat, &heute);
    if !auff.is_empty() {
        out.push(AUFFAELLIG_KOPF.into());
        out.extend(auff.into_iter().map(|a| format!("- {a}")));
    }
    out.join("\n")
}

/// Überschrift über die geprüften Auffälligkeiten – Nova sagt ihm davon den wichtigsten Punkt.
pub const AUFFAELLIG_KOPF: &str = "--- Auffällig (von Nova in seinen Buchungen geprüft – sag ihm den wichtigsten Punkt in einem Satz und ob er das nachkontrollieren will) ---";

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
                let auff = auffaelligkeiten(&stand, &monat, &chrono::Local::now().format("%Y-%m-%d").to_string());
                if !auff.is_empty() {
                    out.push(AUFFAELLIG_KOPF.into());
                    out.extend(auff.into_iter().map(|a| format!("- {a}")));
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
         finanzen beantworten (nie schätzen); nennt er eine Ausgabe, mit ausgabe_eintragen eintragen. Steht im Ergebnis ein \
         Abschnitt „Auffällig“, sag ihm den wichtigsten Punkt konkret (z. B. „Die Miete fehlt diesen Monat noch – magst du das \
         nachschauen?“) statt einer allgemeinen Frage."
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

    #[test]
    fn auffaelliges_wird_gefunden() {
        let stand = json!({
            "income": {"i": {"month": "2026-11", "net": 1600}},
            "expenses": {
                "m1": {"amount": 650, "cat": "miete", "date": "2026-10-01", "note": "Miete"},
                "m2": {"amount": 650, "cat": "miete", "date": "2026-11-01", "note": "Miete"},
                "n1": {"amount": 9.99, "cat": "abos", "date": "2026-10-20", "note": "Netflix"},
                "n2": {"amount": 9.99, "cat": "abos", "date": "2026-11-20", "note": "Netflix"},
                "e1": {"amount": 20, "cat": "lebensmittel", "date": "2026-10-03"},
                "e2": {"amount": 25, "cat": "lebensmittel", "date": "2026-11-04"},
                "e3": {"amount": 30, "cat": "lebensmittel", "date": "2026-11-09"},
                "d1": {"amount": 12.5, "cat": "lebensmittel", "date": "2026-12-05", "note": "Pizza"},
                "d2": {"amount": 12.5, "cat": "lebensmittel", "date": "2026-12-05", "note": "Pizza"},
                "h": {"amount": 240, "cat": "lebensmittel", "date": "2026-12-08", "note": "Einkauf"},
                "s": {"amount": 180, "cat": "sonstiges", "date": "2026-12-09"},
                "z": {"amount": 5, "cat": "transport", "date": "2026-12-30"}
            }
        });
        let a = auffaelligkeiten(&stand, "2026-12", "2026-12-12");
        let alles = a.join("\n");
        assert!(alles.contains("doppelt eingetragen") && alles.contains("12,50"), "{alles}");
        assert!(alles.contains("„Miete“") && alles.contains("fehlt das?"), "{alles}");
        assert!(!alles.contains("Netflix"), "Netflix kommt erst am 20., ist noch nicht fällig: {alles}");
        assert!(alles.contains("240,00 € bei lebensmittel") && alles.contains("Stimmt der Betrag?"), "{alles}");
        assert!(alles.contains("in der Zukunft"), "{alles}");
        assert!(alles.contains("„Sonstiges“"), "{alles}");
        assert!(alles.contains("Lohn für 2026-12"), "{alles}");
        // Ein sauberer Monat meldet nichts
        assert!(auffaelligkeiten(&stand, "2026-11", "2026-11-30").is_empty(), "{:?}", auffaelligkeiten(&stand, "2026-11", "2026-11-30"));
        assert_eq!(vormonat("2027-01"), "2026-12");
    }
}
