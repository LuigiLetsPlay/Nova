//! Dateien und Ordner für Novas Kopf: ansehen, finden, in den Papierkorb legen.
//! Gelöscht wird NIE endgültig – immer nur in den Papierkorb, und Windows/Programme/Profilordner sind tabu.

use super::{arg_str, tool, Plugin, ToolError};
use crate::dateien::{self, groesse_text};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct DateienPlugin {
    /// Legt Pfade in den Papierkorb; Antwort `{ok: [...], fehler: [...], frei: "1,2 GB"}`
    pub papierkorb: Arc<dyn Fn(&[String]) -> Value + Send + Sync>,
}

/// Sucht Dateien/Ordner, deren Name das Stück enthält (Groß/Klein egal). Bricht nach `limit` ab.
pub fn finden(start: &Path, stueck: &str, max: usize, limit: Duration) -> (Vec<(String, u64, bool)>, bool) {
    let s = stueck.to_lowercase();
    let ende = Instant::now() + limit;
    let mut offen = vec![start.to_path_buf()];
    let mut treffer = Vec::new();
    while let Some(ordner) = offen.pop() {
        if Instant::now() >= ende {
            return (treffer, true);
        }
        let Ok(inhalt) = std::fs::read_dir(&ordner) else { continue };
        for e in inhalt.flatten() {
            let Ok(art) = e.file_type() else { continue };
            if art.is_symlink() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.to_lowercase().contains(&s) {
                let bytes = if art.is_dir() { 0 } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
                treffer.push((e.path().to_string_lossy().to_string(), bytes, art.is_dir()));
                if treffer.len() >= max {
                    return (treffer, false);
                }
            }
            // In Systemordner und versteckte Riesen (AppData, node_modules …) nicht absteigen
            if art.is_dir() && !name.starts_with('$') && !["windows", "appdata", "node_modules", ".git", "program files", "program files (x86)", "programdata"].contains(&name.to_lowercase().as_str()) {
                offen.push(e.path());
            }
        }
    }
    (treffer, false)
}

impl Plugin for DateienPlugin {
    fn name(&self) -> &str {
        "dateien"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "ordner_ansehen",
                "Zeigt, was in einem Ordner liegt und wie groß es ist (größte zuerst). Für „was frisst Platz auf D:?“ oder „was liegt in Downloads?“. \
                 Nur ansehen, ändert nichts.",
                json!({"pfad": {"type": "string", "description": "z. B. D:\\ oder C:\\Users\\varo\\Downloads"}}),
                &["pfad"],
            ),
            tool(
                "dateien_finden",
                "Sucht Dateien oder Ordner nach einem Stück vom Namen (z. B. „rechnung“, „.mp4“).",
                json!({"name": {"type": "string"}, "ordner": {"type": "string", "description": "wo gesucht wird (Standard: sein Benutzerordner)"}}),
                &["name"],
            ),
            tool(
                "dateien_loeschen",
                "Legt Dateien/Ordner in den PAPIERKORB (wiederherstellbar, nie endgültig). NUR nach seinem ausdrücklichen Ja zu genau diesen \
                 Pfaden. Windows, Programme und Profilordner lässt Nova immer stehen. Spiele über Steam/Epic deinstallieren, nicht hier.",
                json!({"pfade": {"type": "array", "items": {"type": "string"}, "description": "volle Pfade"}}),
                &["pfade"],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        match tool {
            "ordner_ansehen" => {
                let pfad = arg_str(args, "pfad").unwrap_or("").trim();
                let g = dateien::ordner_groessen(pfad, Duration::from_secs(25)).map_err(ToolError::new)?;
                let mut out = vec![format!(
                    "{pfad}: {} in {} Dateien{}{}",
                    groesse_text(g.bytes),
                    g.dateien,
                    if g.unvollstaendig { " (Zählung abgebrochen, in Wahrheit mehr)" } else { "" },
                    if g.gesperrt > 0 { format!(", {} Ordner durfte ich nicht ansehen", g.gesperrt) } else { String::new() }
                )];
                for k in g.kinder.iter().take(25) {
                    out.push(format!(
                        "- {}{}: {}{}{}",
                        k.name,
                        if k.ordner { "\\" } else { "" },
                        groesse_text(k.bytes),
                        k.alter_tage.map(|t| format!(", zuletzt geändert vor {t} Tagen")).unwrap_or_default(),
                        if k.geschuetzt { " [geschützt – nie löschen]" } else { "" }
                    ));
                }
                if !g.groesste.is_empty() {
                    out.push("Größte einzelne Dateien:".into());
                    out.extend(g.groesste.iter().take(8).map(|d| format!("- {} ({})", d.pfad, groesse_text(d.bytes))));
                }
                Ok(out.join("\n"))
            }
            "dateien_finden" => {
                let name = arg_str(args, "name").unwrap_or("").trim();
                if name.len() < 2 {
                    return Err(ToolError::new("Wonach soll ich suchen? (mindestens 2 Zeichen)"));
                }
                let start = arg_str(args, "ordner").map(str::trim).filter(|o| !o.is_empty()).map(str::to_string).or_else(|| std::env::var("USERPROFILE").ok()).ok_or_else(|| ToolError::new("In welchem Ordner?"))?;
                if !Path::new(&start).is_dir() {
                    return Err(ToolError::new(format!("Den Ordner {start} gibt es nicht.")));
                }
                let (treffer, abgebrochen) = finden(Path::new(&start), name, 40, Duration::from_secs(20));
                if treffer.is_empty() {
                    return Ok(format!("Nichts mit „{name}“ in {start} gefunden{}.", if abgebrochen { " (Suche nach 20 s abgebrochen – nenn mir einen kleineren Ordner)" } else { "" }));
                }
                let mut out = vec![format!("{} Treffer für „{name}“ in {start}{}:", treffer.len(), if abgebrochen { " (Suche abgebrochen, es gibt evtl. mehr)" } else { "" })];
                out.extend(treffer.iter().map(|(p, b, ordner)| if *ordner { format!("- {p}\\ (Ordner)") } else { format!("- {p} ({})", groesse_text(*b)) }));
                Ok(out.join("\n"))
            }
            "dateien_loeschen" => {
                let pfade: Vec<String> = args["pfade"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default();
                if pfade.is_empty() {
                    return Err(ToolError::new("Welche Pfade?"));
                }
                let r = (self.papierkorb)(&pfade);
                let ok = r["ok"].as_array().map(|a| a.len()).unwrap_or(0);
                let fehler: Vec<&str> = r["fehler"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                let mut out = Vec::new();
                if ok > 0 {
                    out.push(format!("{ok} in den Papierkorb gelegt ({} frei, sobald der Papierkorb geleert wird).", r["frei"].as_str().unwrap_or("?")));
                }
                if !fehler.is_empty() {
                    out.push(format!("Nicht gelöscht: {}", fehler.join(" | ")));
                }
                if ok == 0 {
                    return Err(ToolError::new(out.join(" ")));
                }
                Ok(out.join(" "))
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finden_und_loeschen_nur_ueber_den_papierkorb() {
        let d = std::env::temp_dir().join(format!("nova-dateien-tool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("unter").join("node_modules")).unwrap();
        std::fs::write(d.join("Rechnung-Mai.pdf"), b"12345").unwrap();
        std::fs::write(d.join("unter").join("rechnung2.txt"), b"1").unwrap();
        std::fs::write(d.join("unter").join("node_modules").join("rechnung3.txt"), b"1").unwrap();
        let (t, ab) = finden(&d, "rechnung", 40, Duration::from_secs(5));
        assert!(!ab);
        assert_eq!(t.len(), 2, "node_modules wird übersprungen: {t:?}");
        let gerufen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let g = gerufen.clone();
        let p = DateienPlugin {
            papierkorb: Arc::new(move |pfade| {
                g.lock().unwrap().extend(pfade.iter().cloned());
                json!({"ok": [pfade[0]], "fehler": ["C:\\Windows: gehört zu Windows"], "frei": "5 B"})
            }),
        };
        let pfad = d.to_string_lossy().to_string();
        let out = p.handle("dateien_finden", &json!({"name": "Rechnung", "ordner": pfad})).unwrap();
        assert!(out.starts_with("2 Treffer") && out.contains("Rechnung-Mai.pdf (1 MB)"));
        assert!(p.handle("dateien_finden", &json!({"name": "x"})).is_err());
        assert!(p.handle("dateien_finden", &json!({"name": "gibtsnicht", "ordner": pfad})).unwrap().starts_with("Nichts"));
        let out = p.handle("dateien_loeschen", &json!({"pfade": ["D:\\alt.zip", "C:\\Windows"]})).unwrap();
        assert!(out.contains("1 in den Papierkorb") && out.contains("Nicht gelöscht: C:\\Windows"));
        assert_eq!(gerufen.lock().unwrap().len(), 2);
        assert!(p.handle("dateien_loeschen", &json!({"pfade": []})).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
