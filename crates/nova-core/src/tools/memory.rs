//! Gedächtnis-Werkzeuge: Nova lernt Varo kennen.

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use crate::memory::Memory;
use chrono::Local;
use serde_json::{json, Value};

pub struct MemoryPlugin {
    pub memory: Memory,
}

impl Plugin for MemoryPlugin {
    fn name(&self) -> &str {
        "gedaechtnis"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "fakt_merken",
                "Speichert dauerhaft etwas Wichtiges über den Nutzer: Vorlieben, Gewohnheiten, Personen in seinem \
                 Leben, Ziele, Projekte, Abneigungen. Nutze das aktiv, auch ohne Aufforderung, wenn du etwas Neues \
                 und Dauerhaftes über ihn lernst.",
                json!({
                    "inhalt": {"type": "string", "description": "Der Fakt als kurzer Satz"},
                    "kategorie": {"type": "string", "description": "z.B. vorlieben, personen, ziele, gesundheit, arbeit, gewohnheiten"}
                }),
                &["inhalt"],
            ),
            tool(
                "fakt_vergessen",
                "Löscht einen gespeicherten Fakt (z.B. wenn er nicht mehr stimmt).",
                json!({"id": {"type": "integer"}}),
                &["id"],
            ),
            tool(
                "gedaechtnis_suchen",
                "Durchsucht das ganze Gedächtnis: Fakten, Zusammenfassungen früherer Gespräche (PC und Handy) und einzelne Gesprächszeilen. Nutze das, wenn er auf etwas Früheres anspielt, das du nicht im Kontext hast.",
                json!({"suchbegriff": {"type": "string"}}),
                &["suchbegriff"],
            ),
            tool(
                "fokus_setzen",
                "Hält fest, woran der Nutzer gerade arbeitet bzw. was ihm aktuell wichtig ist. Aktualisiere das, wenn \
                 sich seine Prioritäten ändern.",
                json!({"fokus": {"type": "string"}}),
                &["fokus"],
            ),
            tool(
                "getrunken",
                "Der Nutzer hat etwas getrunken. Setzt den Trink-Timer zurück.",
                json!({"menge_ml": {"type": "integer", "description": "Menge in ml, falls bekannt"}}),
                &[],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        let m = &self.memory;
        match tool {
            "fakt_merken" => {
                let content =
                    arg_str(args, "inhalt").ok_or_else(|| ToolError::new("inhalt fehlt"))?;
                let id = m.remember(content, arg_str(args, "kategorie").unwrap_or("allgemein"))?;
                Ok(format!("Gemerkt (ID {id})."))
            }
            "fakt_vergessen" => {
                let id = arg_i64(args, "id").ok_or_else(|| ToolError::new("id fehlt"))?;
                if m.forget(id)? {
                    Ok("Vergessen.".into())
                } else {
                    Err(ToolError::new("Diesen Fakt gibt es nicht."))
                }
            }
            "gedaechtnis_suchen" => {
                let q = arg_str(args, "suchbegriff").unwrap_or("");
                let mut out: Vec<String> = m.search(q)?.iter().map(|f| format!("Fakt ({}) {}", f.id, f.content)).collect();
                // Wörter einzeln, falls der ganze Begriff nicht wörtlich vorkommt
                if out.is_empty() {
                    for w in q.split_whitespace().filter(|w| w.chars().count() >= 4) {
                        for f in m.search(w)? {
                            let line = format!("Fakt ({}) {}", f.id, f.content);
                            if !out.contains(&line) {
                                out.push(line);
                            }
                        }
                    }
                }
                for e in m.search_episodes(q, 5) {
                    out.push(format!("Gespräch {}: {}", e.ts.get(..16).unwrap_or(""), e.summary));
                }
                for l in m.search_log(q, 6, 0) {
                    let short: String = l.text.chars().take(300).collect();
                    out.push(format!("{} {}: {}", l.ts.get(..16).unwrap_or(""), l.role, short));
                }
                if out.is_empty() {
                    return Ok("Nichts gefunden.".into());
                }
                Ok(out.join("\n"))
            }
            "fokus_setzen" => {
                let focus = arg_str(args, "fokus").ok_or_else(|| ToolError::new("fokus fehlt"))?;
                m.set_profile("aktueller_fokus", focus)?;
                Ok("Fokus aktualisiert.".into())
            }
            "getrunken" => {
                let now = Local::now().naive_local();
                let today = now.date().to_string();
                let mut total = if m.get_profile("_trinken_tag").as_deref() == Some(today.as_str())
                {
                    m.get_profile("_trinken_ml")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0)
                } else {
                    0
                };
                total += arg_i64(args, "menge_ml").unwrap_or(250).clamp(0, 5000);
                m.set_profile(
                    "_letztes_trinken",
                    &now.format("%Y-%m-%dT%H:%M:%S").to_string(),
                )?;
                m.set_profile("_trinken_tag", &today)?;
                m.set_profile("_trinken_ml", &total.to_string())?;
                Ok(format!("Notiert. Heute ca. {total} ml getrunken."))
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }

    fn context(&self) -> String {
        let m = &self.memory;
        let today = Local::now().date_naive().to_string();
        let ml = if m.get_profile("_trinken_tag").as_deref() == Some(today.as_str()) {
            m.get_profile("_trinken_ml").unwrap_or_else(|| "0".into())
        } else {
            "0".into()
        };
        let last = m
            .get_profile("_letztes_trinken")
            .unwrap_or_else(|| "unbekannt".into());
        format!("Getrunken heute: ca. {ml} ml (zuletzt: {last}).")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn remember_and_drink() {
        let p = MemoryPlugin {
            memory: Memory::new(Db::in_memory().unwrap()),
        };
        assert!(p
            .handle("fakt_merken", &json!({"inhalt": "Mag Pizza"}))
            .unwrap()
            .contains("Gemerkt"));
        assert!(p.handle("fakt_merken", &json!({})).is_err());
        p.handle("getrunken", &json!({"menge_ml": 300})).unwrap();
        assert!(p.handle("getrunken", &json!({})).unwrap().contains("550"));
        assert!(p.context().contains("550 ml"));
        assert!(p.handle("fakt_vergessen", &json!({"id": 99})).is_err());
    }
}
