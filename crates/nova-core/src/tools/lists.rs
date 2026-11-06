//! Listen (Wunschliste, Einkaufsliste, Ideen …) – gemeinsam für PC und Handy.

use super::{arg_str, tool, Plugin, ToolError};
use crate::memory::Memory;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const KEY: &str = "_listen";

pub struct ListsPlugin {
    pub memory: Memory,
}

fn norm(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Alle Listen: Name -> Einträge.
pub fn all(memory: &Memory) -> BTreeMap<String, Vec<String>> {
    memory.get_profile(KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(memory: &Memory, lists: &BTreeMap<String, Vec<String>>) -> Result<(), ToolError> {
    memory
        .set_profile(KEY, &serde_json::to_string(lists).unwrap_or_default())
        .map_err(|e| ToolError::new(e.to_string()))
}

/// Für den Prompt: kurze Übersicht aller Listen.
pub fn summary(memory: &Memory) -> String {
    let lists = all(memory);
    if lists.is_empty() {
        return String::new();
    }
    lists
        .iter()
        .map(|(name, items)| format!("{name}: {}", if items.is_empty() { "(leer)".into() } else { items.join("; ") }))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Plugin for ListsPlugin {
    fn name(&self) -> &str {
        "listen"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "liste_hinzufuegen",
                "Fügt einer Liste etwas hinzu (z.B. Wunschliste, Einkaufsliste, Ideen). Die Liste wird angelegt, falls es \
                 sie noch nicht gibt.",
                json!({"liste": {"type": "string"}, "eintrag": {"type": "string"}}),
                &["liste", "eintrag"],
            ),
            tool(
                "liste_entfernen",
                "Streicht einen Eintrag von einer Liste (Text oder Teil davon). Ohne eintrag wird die ganze Liste gelöscht.",
                json!({"liste": {"type": "string"}, "eintrag": {"type": "string"}}),
                &["liste"],
            ),
            tool(
                "liste_anzeigen",
                "Gibt eine Liste zurück, ohne Namen alle Listen.",
                json!({"liste": {"type": "string"}}),
                &[],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        let mut lists = all(&self.memory);
        let name = arg_str(args, "liste").map(norm).unwrap_or_default();
        match tool {
            "liste_hinzufuegen" => {
                let item = arg_str(args, "eintrag").unwrap_or("").trim().to_string();
                if name.is_empty() || item.is_empty() {
                    return Err(ToolError::new("liste und eintrag angeben"));
                }
                let list = lists.entry(name.clone()).or_default();
                if !list.iter().any(|i| i.eq_ignore_ascii_case(&item)) {
                    list.push(item.chars().take(300).collect());
                }
                save(&self.memory, &lists)?;
                Ok(format!("Auf „{name}“: {}", lists[&name].join("; ")))
            }
            "liste_entfernen" => {
                let Some(list) = lists.get_mut(&name) else {
                    return Err(ToolError::new(format!("Es gibt keine Liste „{name}“.")));
                };
                match arg_str(args, "eintrag").map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()) {
                    Some(item) => {
                        let before = list.len();
                        list.retain(|i| !i.to_lowercase().contains(&item));
                        if list.len() == before {
                            return Err(ToolError::new("Diesen Eintrag gibt es nicht."));
                        }
                    }
                    None => {
                        lists.remove(&name);
                    }
                }
                save(&self.memory, &lists)?;
                Ok("Erledigt.".into())
            }
            "liste_anzeigen" => {
                if name.is_empty() {
                    let s = summary(&self.memory);
                    return Ok(if s.is_empty() { "Noch keine Listen.".into() } else { s });
                }
                match lists.get(&name) {
                    Some(items) if !items.is_empty() => Ok(items.join("\n")),
                    Some(_) => Ok("Die Liste ist leer.".into()),
                    None => Ok(format!("Es gibt keine Liste „{name}“.")),
                }
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn add_show_remove() {
        let p = ListsPlugin { memory: Memory::new(Db::in_memory().unwrap()) };
        p.handle("liste_hinzufuegen", &json!({"liste": "Wunschliste", "eintrag": "Neue Maus"})).unwrap();
        p.handle("liste_hinzufuegen", &json!({"liste": "wunschliste", "eintrag": "Headset"})).unwrap();
        assert_eq!(p.handle("liste_anzeigen", &json!({"liste": "Wunschliste"})).unwrap(), "Neue Maus\nHeadset");
        p.handle("liste_entfernen", &json!({"liste": "wunschliste", "eintrag": "maus"})).unwrap();
        assert!(summary(&p.memory).contains("wunschliste: Headset"));
    }
}
