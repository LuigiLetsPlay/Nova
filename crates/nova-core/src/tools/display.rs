//! Whiteboard: Nova schiebt Karten auf den Bildschirm (Kalender, Notiz, Liste, Ort, Hinweis, ...).

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub const CARD_TYPES: [&str; 18] = [
    "notiz",
    "liste",
    "kalender",
    "gedaechtnis",
    "ort",
    "hinweis",
    "link",
    "boerse",
    "welt",
    "wetter",
    "gehirn",
    "laufwerke",
    "wetterkarte",
    "diagramm",
    "flug",
    "karte",
    "flugzeuge",
    "ordner",
];

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Card {
    /// Gleiche ID ersetzt eine vorhandene Karte (z.B. Einkaufsliste aktualisieren)
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub text: String,
    pub items: Vec<String>,
    pub place: String,
    pub url: String,
    pub days: i64,
    /// Für Fähigkeiten: der Code, den der Nutzer freigeben soll
    pub code: String,
    /// Knöpfe zum Antippen; ein Klick kommt bei Nova an, als hätte er die Antwort gesagt
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<String>,
    /// Zusatzdaten für die große Bühne (Diagramm-Werte, Flug-Kennung, Weg von/nach)
    #[serde(skip_serializing_if = "Value::is_null")]
    pub daten: Value,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum BoardEvent {
    Show(Card),
    Remove { id: String },
    Clear,
}

pub type Emit = Arc<dyn Fn(BoardEvent) + Send + Sync>;

// ---------------------------------------------------------------------------------------------------------------
// Quittung: Die Oberfläche meldet zurück, ob die Karte wirklich auf dem Bildschirm ist. Erst dann sagt Nova „da“.
// ---------------------------------------------------------------------------------------------------------------

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

static QUITTUNGEN: Mutex<Option<HashMap<String, Result<(), String>>>> = Mutex::new(None);
static NEU: Condvar = Condvar::new();
/// Erst wenn die Oberfläche einmal quittiert hat, wird gewartet (Tests und das Handy haben keine).
static OBERFLAECHE: AtomicBool = AtomicBool::new(false);

/// Die Oberfläche meldet: Karte `id` ist zu sehen (`fehler` = None) oder ging nicht. Leere id = „ich bin bereit“.
pub fn quittieren(id: &str, fehler: Option<String>) {
    OBERFLAECHE.store(true, Ordering::SeqCst);
    if id.is_empty() {
        return;
    }
    let mut q = QUITTUNGEN.lock().unwrap_or_else(|e| e.into_inner());
    let m = q.get_or_insert_with(HashMap::new);
    if m.len() > 50 {
        m.clear();
    }
    m.insert(id.to_string(), fehler.map_or(Ok(()), Err));
    NEU.notify_all();
}

fn vergessen(id: &str) {
    if let Some(m) = QUITTUNGEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(id);
    }
}

/// Wartet höchstens `ms` auf die Quittung. None = keine Oberfläche oder keine Antwort.
fn warte(id: &str, ms: u64) -> Option<Result<(), String>> {
    if !OBERFLAECHE.load(Ordering::SeqCst) {
        return None;
    }
    let bis = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    let mut q = QUITTUNGEN.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(r) = q.as_mut().and_then(|m| m.remove(id)) {
            return Some(r);
        }
        let jetzt = std::time::Instant::now();
        if jetzt >= bis {
            return None;
        }
        q = NEU.wait_timeout(q, bis - jetzt).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// Das Urteil nach dem Zeigen/Wegnehmen.
fn urteil(id: &str, was: &str) -> Result<String, ToolError> {
    match warte(id, 2500) {
        Some(Ok(())) => Ok(format!("GEPRÜFT: {was} ist jetzt auf dem Bildschirm zu sehen (id {id}).")),
        Some(Err(e)) => Err(ToolError::new(format!("NICHT GESCHAFFT: {was} ging auf dem Bildschirm nicht ({e}). Sag ihm das ehrlich."))),
        None if OBERFLAECHE.load(Ordering::SeqCst) => Ok(format!(
            "NICHT GEPRÜFT: {was} ist an die Oberfläche geschickt, aber sie hat nicht bestätigt, dass es zu sehen ist (id {id})."
        )),
        None => Ok(format!("Karte angezeigt (id {id}).")),
    }
}

pub struct DisplayPlugin {
    pub emit: Emit,
}

fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    s.split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

impl Plugin for DisplayPlugin {
    fn name(&self) -> &str {
        "whiteboard"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "anzeigen",
                "Schiebt eine Karte auf das Whiteboard neben dir. Nutze das, wann immer etwas Sichtbares hilft: \
                 Kalender bei Terminfragen, eine Liste (Einkauf, To-dos, Schritte), eine Notiz mit Details, die man nicht \
                 vorlesen will (Zahlen, Code, Adressen), einen Ort auf der Karte, einen Link, das Gedächtnis, oder \
                 ein großes Markt-Cockpit (typ boerse; in „text“ optional die Wunschkurse wie „Tesla, Bitcoin, DAX“) \
                 mit lebendigen Charts, oder das Welt-Netz (typ welt; in „text“ optional ein News-Thema) – ein \
                 drehender Globus mit den aktuellen Nachrichten und wo auf der Welt sie passieren. Für das Wetter (typ \
                 wetter) zoomt der Globus nach Südtirol und zeigt die Vorschau – nutze das, wenn er nach dem Wetter fragt. \
                 Sagt er „zeig mir dein Gehirn“ oder „Nexus“ (o. Ä.), nimm typ gehirn: der Assistent weicht und dein \
                 vernetzter Kern (Nexus) erscheint – eine Technik-Kugel aus Ringen und Knoten mit deinen Bereichen \
                 (über ihn, Content Creation, Finanzen, über andere, Kalender, Welt-Netz, Fähigkeiten). \
                 boerse, welt, wetter und gehirn öffnen sich als Vollbild; du selbst trittst dabei kurz beiseite. Zum \
                 Schließen: karte_entfernen mit id \"boerse\", \"welt\", \"wetter\" bzw. \"gehirn\". \
                 Laufwerke/Speicher (typ laufwerke): live Diagramme – SSD/HDD, wie voll, was drauf liegt. Wetter-Karte (typ \
                 wetterkarte, in „text“ die Region: deutschland, oesterreich, schweiz, italien, suedtirol oder europa): \
                 Landkarte mit dem aktuellen Wetter in vielen Städten. Diagramm (typ diagramm): baue JEDES Diagramm live aus \
                 echten Zahlen, die du gerade hast (Werkzeug-Ergebnis, Recherche) – nie Zahlen erfinden. Flug in 3D \
                 nachstellen (typ flug, daten {kennung, zeit}): echte Flugbahn zum Drehen. Große Karte (typ karte, ort = \
                 Ort, Adresse oder Gebäude, text = karte|satellit|streetview|3d). Weg von A nach B: erst weg_berechnen, \
                 dann typ karte mit daten {von, nach, modus}. Flugzeuge live: typ flugzeuge. Nie Webseiten wie Flightradar \
                 oder Google Maps im Browser öffnen. Ordner/Laufwerk durchstöbern (typ ordner, ort = Pfad wie „D:\\“): \
                 Balken je Unterordner, er kann reinklicken und selbst in den Papierkorb legen. laufwerke, wetterkarte, \
                 diagramm, flug, karte und ordner erscheinen groß auf der Bühne; schließen mit id \"buehne\". \
                 Sag dabei nur kurz, was du zeigst – lies den Inhalt nicht komplett vor.",
                json!({
                    "typ": {"type": "string", "enum": CARD_TYPES},
                    "titel": {"type": "string"},
                    "text": {"type": "string", "description": "Für notiz/hinweis. Zeilenumbrüche erlaubt."},
                    "punkte": {"type": "array", "items": {"type": "string"}, "description": "Für liste"},
                    "ort": {"type": "string", "description": "Für ort: Adresse oder Name"},
                    "url": {"type": "string", "description": "Für link: https-Adresse"},
                    "tage": {"type": "integer", "description": "Für kalender: wie viele Tage (Standard 7)"},
                    "knoepfe": {"type": "array", "items": {"type": "string"}, "description": "Optional, max. 4: Antwort-Knöpfe, z. B. [\"Ja, lernen\", \"Nein\"]. Klickt er einen, bekommst du das sofort als seine Antwort. Ideal für Ja/Nein-Fragen (z. B. ob du einen Skill lernen sollst)."},
                    "daten": {"type": "object", "description": "Für diagramm: {\"art\": \"balken\"|\"torte\"|\"linie\", \"einheit\": \"GB\", \"werte\": [{\"name\": \"…\", \"wert\": 12.5}]} (max. 24 Werte, echte Zahlen). Für flug: {kennung, zeit}. Für karte mit Weg: {von, nach, modus}."},
                    "id": {"type": "string", "description": "Optional. Gleiche ID ersetzt die alte Karte."}
                }),
                &["typ", "titel"],
            ),
            tool(
                "karte_entfernen",
                "Entfernt eine Karte vom Whiteboard (id) oder alle Karten (id weglassen).",
                json!({"id": {"type": "string"}}),
                &[],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        match tool {
            "anzeigen" => {
                let kind = arg_str(args, "typ").unwrap_or("notiz").to_lowercase();
                if !CARD_TYPES.contains(&kind.as_str()) {
                    return Err(ToolError::new(format!(
                        "Unbekannter Typ. Erlaubt: {}",
                        CARD_TYPES.join(", ")
                    )));
                }
                let title = arg_str(args, "titel").unwrap_or("").to_string();
                let url = arg_str(args, "url").unwrap_or("").to_string();
                if kind == "link" && !url.to_lowercase().starts_with("https://") {
                    return Err(ToolError::new("Link braucht eine https-Adresse."));
                }
                let place = arg_str(args, "ort").unwrap_or("").to_string();
                if (kind == "ort" || kind == "ordner") && place.is_empty() {
                    return Err(ToolError::new("ort fehlt."));
                }
                let daten = args.get("daten").filter(|d| d.is_object()).cloned().unwrap_or(Value::Null);
                if kind == "diagramm" {
                    let werte = daten["werte"].as_array().map(|w| w.len()).unwrap_or(0);
                    let echt = daten["werte"].as_array().is_some_and(|w| w.iter().all(|x| x["wert"].is_number() && x["name"].is_string()));
                    if werte == 0 || werte > 24 || !echt {
                        return Err(ToolError::new("diagramm braucht daten.werte: 1 bis 24 Einträge {name, wert} mit echten Zahlen."));
                    }
                }
                if kind == "flug" && daten["kennung"].as_str().is_none_or(|k| k.trim().is_empty()) {
                    return Err(ToolError::new("flug braucht daten.kennung (Rufzeichen oder Kennzeichen)."));
                }
                let items = args
                    .get("punkte")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let id = arg_str(args, "id").map(slug).unwrap_or_else(|| {
                    let base = if title.is_empty() {
                        kind.clone()
                    } else {
                        slug(&title)
                    };
                    format!("{kind}-{base}")
                });
                let card = Card {
                    id: id.clone(),
                    kind,
                    title,
                    text: arg_str(args, "text").unwrap_or("").to_string(),
                    items,
                    place,
                    url,
                    days: arg_i64(args, "tage").unwrap_or(7).clamp(1, 60),
                    code: String::new(),
                    buttons: args
                        .get("knoepfe")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(|v| v.as_str()).map(|s| s.chars().take(40).collect()).take(4).collect())
                        .unwrap_or_default(),
                    daten,
                };
                vergessen(&id);
                (self.emit)(BoardEvent::Show(card));
                urteil(&id, "Die Karte")
            }
            "karte_entfernen" => {
                let q = match arg_str(args, "id") {
                    Some(id) => {
                        let id = slug(id);
                        let q = format!("weg:{id}");
                        vergessen(&q);
                        (self.emit)(BoardEvent::Remove { id });
                        q
                    }
                    None => {
                        vergessen("weg:");
                        (self.emit)(BoardEvent::Clear);
                        "weg:".to_string()
                    }
                };
                match warte(&q, 1500) {
                    Some(Ok(())) => Ok("GEPRÜFT: ist vom Bildschirm weg.".into()),
                    Some(Err(e)) => Err(ToolError::new(format!("NICHT GESCHAFFT: Wegnehmen ging nicht ({e})."))),
                    None if OBERFLAECHE.load(Ordering::SeqCst) => Ok("NICHT GEPRÜFT: Wegnehmen geschickt, die Oberfläche hat es nicht bestätigt.".into()),
                    None => Ok("Erledigt.".into()),
                }
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn plugin() -> (DisplayPlugin, Arc<Mutex<Vec<BoardEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let e = events.clone();
        (
            DisplayPlugin {
                emit: Arc::new(move |ev| e.lock().unwrap().push(ev)),
            },
            events,
        )
    }

    #[test]
    fn shows_and_replaces_by_id() {
        let (p, ev) = plugin();
        p.handle(
            "anzeigen",
            &json!({"typ": "liste", "titel": "Einkauf", "punkte": ["Milch", "Eier"]}),
        )
        .unwrap();
        p.handle(
            "anzeigen",
            &json!({"typ": "liste", "titel": "Einkauf", "punkte": ["Milch"]}),
        )
        .unwrap();
        let ev = ev.lock().unwrap();
        let ids: Vec<_> = ev
            .iter()
            .map(|e| match e {
                BoardEvent::Show(c) => c.id.clone(),
                _ => String::new(),
            })
            .collect();
        assert_eq!(ids, vec!["liste-einkauf", "liste-einkauf"]);
        let json = serde_json::to_value(&ev[0]).unwrap();
        assert_eq!(json["action"], "show");
        assert_eq!(json["type"], "liste");
        assert_eq!(json["items"][1], "Eier");
    }

    #[test]
    fn validates_and_clears() {
        let (p, ev) = plugin();
        assert!(p
            .handle("anzeigen", &json!({"typ": "video", "titel": "x"}))
            .is_err());
        assert!(p
            .handle(
                "anzeigen",
                &json!({"typ": "link", "titel": "x", "url": "javascript:alert(1)"})
            )
            .is_err());
        assert!(p
            .handle("anzeigen", &json!({"typ": "ort", "titel": "x"}))
            .is_err());
        p.handle("karte_entfernen", &json!({})).unwrap();
        p.handle("karte_entfernen", &json!({"id": "Liste Einkauf"}))
            .unwrap();
        let ev = ev.lock().unwrap();
        assert_eq!(ev[0], BoardEvent::Clear);
        assert_eq!(
            ev[1],
            BoardEvent::Remove {
                id: "liste-einkauf".into()
            }
        );
    }

    #[test]
    fn buehne_karten_brauchen_echte_daten() {
        let (p, events) = plugin();
        assert!(p.handle("anzeigen", &json!({"typ": "diagramm", "titel": "Speicher"})).unwrap_err().0.contains("daten.werte"));
        assert!(p.handle("anzeigen", &json!({"typ": "diagramm", "titel": "x", "daten": {"werte": [{"name": "a", "wert": "viel"}]}})).is_err());
        assert!(p.handle("anzeigen", &json!({"typ": "flug", "titel": "Flug"})).unwrap_err().0.contains("kennung"));
        assert!(p.handle("anzeigen", &json!({"typ": "ordner", "titel": "D"})).unwrap_err().0.contains("ort fehlt"));
        p.handle("anzeigen", &json!({"typ": "diagramm", "titel": "Speicher", "daten": {"art": "balken", "einheit": "GB", "werte": [{"name": "Spiele", "wert": 312.5}]}})).unwrap();
        p.handle("anzeigen", &json!({"typ": "karte", "titel": "Weg", "ort": "München", "daten": {"von": "Bozen", "nach": "München", "modus": "auto"}})).unwrap();
        let e = events.lock().unwrap();
        let BoardEvent::Show(c) = &e[0] else { panic!() };
        assert_eq!(c.daten["werte"][0]["wert"], 312.5);
        let v = serde_json::to_value(&e[1]).unwrap();
        assert_eq!(v["daten"]["nach"], "München");
        assert_eq!(v["type"], "karte");
    }
}
