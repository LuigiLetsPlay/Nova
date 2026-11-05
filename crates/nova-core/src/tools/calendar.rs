//! Kalender-Werkzeuge.

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use crate::calendar::{parse_dt, Calendar, NewEvent, KINDS, RECURRENCES};
use chrono::{Duration, Local};
use serde_json::{json, Value};

pub struct CalendarPlugin {
    pub calendar: Calendar,
}

impl Plugin for CalendarPlugin {
    fn name(&self) -> &str {
        "kalender"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "kalender_eintragen",
                "Trägt einen Termin, Geburtstag, eine Erinnerung oder Aufgabe in den Kalender ein. Geburtstage \
                 wiederholen sich automatisch jährlich. Erwähnt der Nutzer nebenbei einen Termin oder Geburtstag, trag \
                 ihn ein und sag kurz Bescheid.",
                json!({
                    "titel": {"type": "string"},
                    "start": {"type": "string", "description": "ISO-Format, z.B. 2026-11-07T15:00 oder 2026-03-14 für einen Geburtstag"},
                    "art": {"type": "string", "enum": KINDS},
                    "wiederholung": {"type": "string", "enum": RECURRENCES},
                    "erinnern_minuten_vorher": {"type": "integer", "description": "Standard 15; Geburtstag 0 = am Tag um 9 Uhr"},
                    "notiz": {"type": "string"}
                }),
                &["titel", "start"],
            ),
            tool(
                "kalender_anzeigen",
                "Zeigt Einträge in einem Zeitraum.",
                json!({
                    "von": {"type": "string", "description": "ISO-Datum, Standard: jetzt"},
                    "tage": {"type": "integer", "description": "Anzahl Tage, Standard 7"}
                }),
                &[],
            ),
            tool(
                "kalender_suchen",
                "Sucht Einträge nach Titel (liefert IDs, z.B. zum Löschen).",
                json!({"suchbegriff": {"type": "string"}}),
                &["suchbegriff"],
            ),
            tool(
                "kalender_loeschen",
                "Löscht einen Eintrag samt Wiederholungen. Nur nach Bestätigung durch den Nutzer.",
                json!({"id": {"type": "integer"}}),
                &["id"],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        let c = &self.calendar;
        match tool {
            "kalender_eintragen" => {
                let id = c
                    .add(NewEvent {
                        title: arg_str(args, "titel").unwrap_or("").into(),
                        start: arg_str(args, "start").unwrap_or("").into(),
                        kind: arg_str(args, "art").map(Into::into),
                        recurrence: arg_str(args, "wiederholung").map(Into::into),
                        remind_minutes_before: arg_i64(args, "erinnern_minuten_vorher"),
                        notes: arg_str(args, "notiz").map(Into::into),
                    })
                    .map_err(|e| ToolError::new(format!("Konnte nicht eintragen: {e}")))?;
                Ok(format!("Eingetragen (ID {id})."))
            }
            "kalender_anzeigen" => {
                let lo = match arg_str(args, "von") {
                    Some(v) => parse_dt(v)?,
                    None => Local::now().naive_local(),
                };
                let days = arg_i64(args, "tage").unwrap_or(7).clamp(1, 366);
                let occ = c.occurrences(lo, lo + Duration::days(days))?;
                if occ.is_empty() {
                    return Ok("Keine Einträge in diesem Zeitraum.".into());
                }
                Ok(occ
                    .iter()
                    .map(|o| o.describe())
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "kalender_suchen" => {
                let hits = c.find(arg_str(args, "suchbegriff").unwrap_or(""))?;
                if hits.is_empty() {
                    return Ok("Nichts gefunden.".into());
                }
                Ok(hits
                    .iter()
                    .map(|e| {
                        format!(
                            "[{}] {} – {} ({}, {})",
                            e.id,
                            e.start.format("%d.%m.%Y %H:%M"),
                            e.title,
                            e.kind,
                            e.recurrence
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "kalender_loeschen" => {
                let id = arg_i64(args, "id").ok_or_else(|| ToolError::new("id fehlt"))?;
                if c.delete(id)? {
                    Ok("Gelöscht.".into())
                } else {
                    Err(ToolError::new("Diesen Eintrag gibt es nicht."))
                }
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }

    fn context(&self) -> String {
        let occ = self
            .calendar
            .upcoming(Local::now().naive_local(), 7)
            .unwrap_or_default();
        if occ.is_empty() {
            return "Kalender nächste 7 Tage: leer.".into();
        }
        let lines: Vec<_> = occ.iter().take(15).map(|o| o.describe()).collect();
        format!("Kalender nächste 7 Tage:\n{}", lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn add_show_delete() {
        let p = CalendarPlugin {
            calendar: Calendar::new(Db::in_memory().unwrap()),
        };
        let out = p
            .handle(
                "kalender_eintragen",
                &json!({"titel": "Opa", "start": "1950-06-01", "art": "geburtstag"}),
            )
            .unwrap();
        assert!(out.contains("Eingetragen"));
        assert!(p
            .handle(
                "kalender_anzeigen",
                &json!({"von": "2027-05-30", "tage": 5})
            )
            .unwrap()
            .contains("Opa"));
        assert!(p
            .handle(
                "kalender_eintragen",
                &json!({"titel": "x", "start": "kein datum"})
            )
            .is_err());
        assert!(p
            .handle("kalender_suchen", &json!({"suchbegriff": "opa"}))
            .unwrap()
            .contains("[1]"));
        assert!(p.handle("kalender_loeschen", &json!({"id": 1})).is_ok());
        assert!(p.handle("kalender_loeschen", &json!({"id": 1})).is_err());
    }
}
