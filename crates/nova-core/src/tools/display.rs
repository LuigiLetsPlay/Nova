//! Whiteboard: Nova schiebt Karten auf den Bildschirm (Kalender, Notiz, Liste, Ort, Hinweis, ...).

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub const CARD_TYPES: [&str; 11] = [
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
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum BoardEvent {
    Show(Card),
    Remove { id: String },
    Clear,
}

pub type Emit = Arc<dyn Fn(BoardEvent) + Send + Sync>;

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
                if kind == "ort" && place.is_empty() {
                    return Err(ToolError::new("ort fehlt."));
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
                };
                (self.emit)(BoardEvent::Show(card));
                Ok(format!("Karte angezeigt (id {id})."))
            }
            "karte_entfernen" => {
                match arg_str(args, "id") {
                    Some(id) => (self.emit)(BoardEvent::Remove { id: slug(id) }),
                    None => (self.emit)(BoardEvent::Clear),
                }
                Ok("Erledigt.".into())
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
}
