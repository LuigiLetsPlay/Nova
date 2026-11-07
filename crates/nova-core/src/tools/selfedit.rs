//! Nova verändert sich selbst: Aussehen (die ganze Oberfläche), Verhalten (eigene Regeln) und Einstellungen.
//!
//! Die Oberfläche (HTML/CSS/JS) liegt im Programm. Ändert Nova sie, landet eine vollständige Kopie unter
//! `oberflaeche/entwurf/`. Nach der Freigabe wird sie zu `oberflaeche/aktiv/`, und die App lädt ihre Dateien von
//! dort (die alte Version bleibt als `oberflaeche/vorher/` für „rückgängig“). Lädt eine kaputte Oberfläche nicht,
//! fällt die App von selbst auf das Original zurück.

use super::display::{BoardEvent, Card, Emit};
use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use crate::memory::Memory;
use crate::settings::Settings;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

pub type Bundled = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;
pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub const RULES_KEY: &str = "_eigene_regeln";
const MAX_RULES: usize = 40;

pub struct SelfEditPlugin {
    /// `<App-Daten>/oberflaeche`
    pub ui_dir: PathBuf,
    /// Dateinamen der eingebauten Oberfläche
    pub bundled_files: Vec<String>,
    pub bundled: Bundled,
    pub emit: Emit,
    /// Oberfläche neu laden, sobald Nova fertig gesprochen hat
    pub reload: Notify,
    pub memory: Memory,
    pub settings: Arc<RwLock<Settings>>,
    pub settings_path: PathBuf,
    /// Version des Programms. Weicht die Basis der eigenen Oberfläche davon ab, gibt es Neuerungen im Original.
    pub version: String,
}

/// Merkt sich, auf welcher Programmversion eine eigene Oberfläche beruht (wird nie ausgeliefert).
const BASIS: &str = ".basis";

pub fn valid_file(name: &str) -> bool {
    let ok_chars = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let ext_ok = [".html", ".css", ".js", ".svg", ".json"]
        .iter()
        .any(|e| name.ends_with(e));
    ok_chars && ext_ok && !name.starts_with('.') && !name.contains("..") && name.len() <= 60
}

/// Ordner, aus dem die App gerade lädt (None = eingebaute Oberfläche).
pub fn active_dir(ui_dir: &Path) -> Option<PathBuf> {
    let d = ui_dir.join("aktiv");
    d.join("index.html").is_file().then_some(d)
}

/// Eine Datei so, wie die App sie gerade ausliefert.
pub fn serve(
    ui_dir: &Path,
    bundled: &dyn Fn(&str) -> Option<Vec<u8>>,
    file: &str,
) -> Option<Vec<u8>> {
    if !valid_file(file) {
        return None;
    }
    match active_dir(ui_dir) {
        Some(d) => std::fs::read(d.join(file)).ok(),
        None => bundled(file),
    }
}

/// Beruht die eigene Oberfläche auf dieser Programmversion?
pub fn custom_current(ui_dir: &Path, version: &str) -> bool {
    active_dir(ui_dir).is_some_and(|d| std::fs::read_to_string(d.join(BASIS)).unwrap_or_default().trim() == version)
}

/// Was das Fenster lädt: die eigene Oberfläche nur, wenn sie zur installierten Version passt. Nach einem Update
/// läuft sonst das Original (eine alte Oberfläche passt nicht mehr zum neuen Programm und würde Fehler machen),
/// bis Nova die Neuerungen in seine Fassung übernommen hat.
pub fn serve_live(
    ui_dir: &Path,
    version: &str,
    bundled: &dyn Fn(&str) -> Option<Vec<u8>>,
    file: &str,
) -> Option<Vec<u8>> {
    if !valid_file(file) {
        return None;
    }
    if custom_current(ui_dir, version) {
        serve(ui_dir, bundled, file)
    } else {
        bundled(file)
    }
}

/// Übernimmt den Entwurf. Gibt false zurück, wenn es keinen gibt.
pub fn approve(ui_dir: &Path) -> std::io::Result<bool> {
    let draft = ui_dir.join("entwurf");
    if !draft.is_dir() {
        return Ok(false);
    }
    let (active, before) = (ui_dir.join("aktiv"), ui_dir.join("vorher"));
    if before.exists() {
        std::fs::remove_dir_all(&before)?;
    }
    if active.exists() {
        std::fs::rename(&active, &before)?;
    }
    std::fs::rename(&draft, &active)?;
    Ok(true)
}

pub fn reject(ui_dir: &Path) -> std::io::Result<()> {
    let draft = ui_dir.join("entwurf");
    if draft.exists() {
        std::fs::remove_dir_all(draft)?;
    }
    Ok(())
}

/// Zurück zum Original (oder mit `nur_letzte` zur vorherigen Version).
pub fn reset(ui_dir: &Path, only_last: bool) -> std::io::Result<()> {
    reject(ui_dir)?;
    let (active, before) = (ui_dir.join("aktiv"), ui_dir.join("vorher"));
    if active.exists() {
        std::fs::remove_dir_all(&active)?;
    }
    if only_last && before.is_dir() {
        std::fs::rename(&before, &active)?;
    }
    Ok(())
}

pub fn rules(memory: &Memory) -> Vec<String> {
    memory
        .get_profile(RULES_KEY)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Einstellungen, die Nova selbst ändern darf (keine Schlüssel, kein Modell).
const EDITABLE: [&str; 10] = [
    "user_name",
    "elevenlabs_voice_id",
    "wake_word",
    "listen_mode",
    "effort",
    "water_interval_min",
    "proactive_interval_min",
    "active_from",
    "active_to",
    "computer_use",
];

impl SelfEditPlugin {
    fn draft_dir(&self) -> PathBuf {
        self.ui_dir.join("entwurf")
    }

    /// Legt den Entwurf als vollständige Kopie der aktuellen Oberfläche an.
    fn ensure_draft(&self) -> Result<PathBuf, ToolError> {
        let draft = self.draft_dir();
        if draft.is_dir() {
            return Ok(draft);
        }
        let io = |e: std::io::Error| ToolError::new(e.to_string());
        std::fs::create_dir_all(&draft).map_err(io)?;
        let basis = match active_dir(&self.ui_dir) {
            Some(d) => std::fs::read_to_string(d.join(BASIS)).unwrap_or_default(),
            None => self.version.clone(),
        };
        std::fs::write(draft.join(BASIS), basis).map_err(io)?;
        for f in self.files_current() {
            if let Some(bytes) = serve(&self.ui_dir, &*self.bundled, &f) {
                std::fs::write(draft.join(&f), bytes).map_err(io)?;
            }
        }
        Ok(draft)
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| valid_file(n))
            .collect();
        v.sort();
        v
    }

    fn files_current(&self) -> Vec<String> {
        match active_dir(&self.ui_dir) {
            Some(d) => Self::files_in(&d),
            None => self.bundled_files.clone(),
        }
    }

    /// Inhalt im Entwurf, sonst wie aktuell ausgeliefert.
    fn read(&self, file: &str) -> Option<String> {
        let draft = self.draft_dir().join(file);
        let bytes = if self.draft_dir().is_dir() {
            std::fs::read(draft).ok()
        } else {
            serve(&self.ui_dir, &*self.bundled, file)
        }?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn change(&self, args: &Value) -> Result<String, ToolError> {
        let file = arg_str(args, "datei").ok_or_else(|| ToolError::new("datei fehlt"))?;
        if !valid_file(file) {
            return Err(ToolError::new(
                "Ungültiger Dateiname (nur .html/.css/.js/.svg/.json, keine Ordner).",
            ));
        }
        let new_content = if let Some(full) = args.get("inhalt").and_then(Value::as_str) {
            full.to_string()
        } else {
            let mut text = self.read(file).ok_or_else(|| {
                ToolError::new("Datei gibt es nicht. Für eine neue Datei: inhalt angeben.")
            })?;
            let changes = args
                .get("ersetzungen")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if changes.is_empty() {
                return Err(ToolError::new(
                    "Gib ersetzungen [{alt, neu}] oder den kompletten inhalt an.",
                ));
            }
            for (i, c) in changes.iter().enumerate() {
                let old = c["alt"].as_str().unwrap_or("");
                let new = c["neu"].as_str().unwrap_or("");
                let n = if old.is_empty() {
                    0
                } else {
                    text.matches(old).count()
                };
                if n != 1 {
                    return Err(ToolError::new(format!(
                        "Ersetzung {}: der alte Text kommt {n}-mal vor, muss aber genau einmal vorkommen. Lies die Datei \
                         mit oberflaeche_lesen und nimm mehr Kontext. (Nichts wurde geändert.)",
                        i + 1
                    )));
                }
                text = text.replacen(old, new, 1);
            }
            text
        };
        let draft = self.ensure_draft()?;
        std::fs::write(draft.join(file), new_content).map_err(|e| ToolError::new(e.to_string()))?;
        Ok(format!(
            "{file} im Entwurf geändert. Wenn alles fertig ist: oberflaeche_fertig."
        ))
    }

    fn finish(&self, args: &Value) -> Result<String, ToolError> {
        if !self.draft_dir().is_dir() {
            return Err(ToolError::new("Es gibt keinen Entwurf."));
        }
        if !self.draft_dir().join("index.html").is_file() {
            return Err(ToolError::new("Im Entwurf fehlt index.html."));
        }
        if args
            .get("neuerungen_uebernommen")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            std::fs::write(self.draft_dir().join(BASIS), &self.version)
                .map_err(|e| ToolError::new(e.to_string()))?;
        }
        let what = arg_str(args, "beschreibung").unwrap_or("Neues Aussehen");
        let auto = self
            .settings
            .read()
            .map(|s| s.skills_auto_approve)
            .unwrap_or(false)
            && !crate::wache::wache().strict();
        if auto {
            approve(&self.ui_dir).map_err(|e| ToolError::new(e.to_string()))?;
            (self.reload)();
            return Ok(
                "Übernommen. Die Oberfläche lädt neu, sobald du fertig gesprochen hast.".into(),
            );
        }
        (self.emit)(BoardEvent::Show(Card {
            id: "oberflaeche-entwurf".into(),
            kind: "aenderung".into(),
            title: "Neues Aussehen".into(),
            text: what.to_string(),
            ..Card::default()
        }));
        Ok("Auf dem Whiteboard zur Freigabe gezeigt. Sag kurz, was sich ändert. Nach dem Klick auf „Übernehmen“ lädt \
            die Oberfläche neu."
            .into())
    }

    fn set_setting(&self, args: &Value) -> Result<String, ToolError> {
        let key = arg_str(args, "name").ok_or_else(|| ToolError::new("name fehlt"))?;
        if !EDITABLE.contains(&key) {
            return Err(ToolError::new(format!(
                "Darf ich nicht ändern. Erlaubt: {}",
                EDITABLE.join(", ")
            )));
        }
        let value = args.get("wert").cloned().unwrap_or(Value::Null);
        let mut s = self
            .settings
            .read()
            .map(|s| s.clone())
            .map_err(|_| ToolError::new("Einstellungen gesperrt"))?;
        let mut v = serde_json::to_value(&s).map_err(|e| ToolError::new(e.to_string()))?;
        let typed = match (&v[key], &value) {
            (Value::Number(_), Value::String(t)) => t
                .trim()
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| ToolError::new("Zahl erwartet"))?,
            (Value::Bool(_), Value::String(t)) => Value::Bool(matches!(
                t.to_lowercase().as_str(),
                "true" | "ja" | "an" | "1"
            )),
            (Value::String(_), Value::Number(n)) => Value::String(n.to_string()),
            _ => value,
        };
        v[key] = typed;
        s = serde_json::from_value(v).map_err(|e| ToolError::new(format!("Falscher Wert: {e}")))?;
        if key == "listen_mode" && !["taste", "immer"].contains(&s.listen_mode.as_str()) {
            return Err(ToolError::new("listen_mode: taste oder immer"));
        }
        if key == "effort" && !["low", "medium", "high"].contains(&s.effort.as_str()) {
            return Err(ToolError::new("effort: low, medium oder high"));
        }
        s.save(&self.settings_path)
            .map_err(|e| ToolError::new(e.to_string()))?;
        *self
            .settings
            .write()
            .map_err(|_| ToolError::new("Einstellungen gesperrt"))? = s;
        Ok("Geändert.".into())
    }
}

impl Plugin for SelfEditPlugin {
    fn name(&self) -> &str {
        "selbst"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "oberflaeche_lesen",
                "Liest eine Datei deiner eigenen Oberfläche (dein Aussehen: index.html, style.css, app.js mit Augen, \
                 Strahlenkranz, Whiteboard-Karten, Animationen). Ohne datei: Liste aller Dateien. Lies immer zuerst, \
                 bevor du änderst. Mit original=true liest du die mitgelieferte Originalversion (z.B. um Neuerungen \
                 aus einem Update in deine eigene Oberfläche zu übernehmen).",
                json!({"datei": {"type": "string"}, "original": {"type": "boolean"}}),
                &[],
            ),
            tool(
                "oberflaeche_aendern",
                "Ändert deine Oberfläche, wenn sich der Nutzer ein anderes Aussehen oder Verhalten der App wünscht \
                 (Farben, Augenform, Animationen, Layout, neue Bedienelemente, alles). Ersetzt Textstellen (jedes `alt` \
                 muss genau einmal vorkommen) oder schreibt mit `inhalt` die ganze Datei. Mehrere Aufrufe sammeln sich \
                 in einem Entwurf. Die App ist reines HTML/CSS/JavaScript (kein Framework, Tauri v2, \
                 window.__TAURI__.core.invoke). Halte die vorhandenen Funktionen (Mikrofon, Einstellungen, Karten) \
                 am Laufen.",
                json!({
                    "datei": {"type": "string"},
                    "ersetzungen": {"type": "array", "items": {"type": "object", "properties": {"alt": {"type": "string"}, "neu": {"type": "string"}}, "required": ["alt", "neu"]}},
                    "inhalt": {"type": "string", "description": "Kompletter neuer Inhalt (für neue Dateien oder komplette Neufassung)"}
                }),
                &["datei"],
            ),
            tool(
                "oberflaeche_fertig",
                "Schließt den Entwurf ab und legt ihn dem Nutzer zur Freigabe vor.",
                json!({
                    "beschreibung": {"type": "string", "description": "Ein Satz: was sich ändert"},
                    "neuerungen_uebernommen": {"type": "boolean", "description": "true, wenn du damit die Neuerungen aus dem aktuellen Original übernommen hast"}
                }),
                &["beschreibung"],
            ),
            tool(
                "oberflaeche_zuruecksetzen",
                "Verwirft den Entwurf. Mit `ganz`: zurück zum Original-Aussehen. Mit `letzte`: die letzte übernommene \
                 Änderung rückgängig machen.",
                json!({"wie": {"type": "string", "enum": ["entwurf", "letzte", "ganz"]}}),
                &["wie"],
            ),
            tool(
                "verhalten_anpassen",
                "Merkt sich eine dauerhafte Regel für dein Verhalten, wenn der Nutzer sich wünscht, dass du anders \
                 bist (\"sprich kürzer\", \"nenn mich Chef\", \"sei frecher\", \"frag nicht so oft nach\"). Gilt ab sofort \
                 in jedem Gespräch. Mit `entfernen` (Nummer aus der Liste) löschst du eine Regel.",
                json!({"regel": {"type": "string"}, "entfernen": {"type": "integer"}}),
                &[],
            ),
            tool(
                "einstellung_aendern",
                "Ändert eine deiner Einstellungen, wenn der Nutzer es wünscht. Erlaubt: user_name, elevenlabs_voice_id \
                 (Stimme), wake_word, listen_mode (taste/immer), effort (low/medium/high), water_interval_min, \
                 proactive_interval_min, active_from, active_to, computer_use (true/false).",
                json!({"name": {"type": "string", "enum": EDITABLE}, "wert": {}}),
                &["name", "wert"],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        let io = |e: std::io::Error| ToolError::new(e.to_string());
        match tool {
            "oberflaeche_lesen"
                if args
                    .get("original")
                    .and_then(Value::as_bool)
                    .unwrap_or(false) =>
            {
                match arg_str(args, "datei") {
                    None => Ok(self.bundled_files.join("\n")),
                    Some(f) if valid_file(f) => (self.bundled)(f)
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .ok_or_else(|| ToolError::new("Gibt es im Original nicht.")),
                    Some(_) => Err(ToolError::new("Ungültiger Dateiname")),
                }
            }
            "oberflaeche_lesen" => match arg_str(args, "datei") {
                None => {
                    let files = if self.draft_dir().is_dir() {
                        Self::files_in(&self.draft_dir())
                    } else {
                        self.files_current()
                    };
                    Ok(files.join("\n"))
                }
                Some(f) if valid_file(f) => {
                    self.read(f).ok_or_else(|| ToolError::new("Gibt es nicht."))
                }
                Some(_) => Err(ToolError::new("Ungültiger Dateiname")),
            },
            "oberflaeche_aendern" => self.change(args),
            "oberflaeche_fertig" => self.finish(args),
            "oberflaeche_zuruecksetzen" => {
                match arg_str(args, "wie").unwrap_or("entwurf") {
                    "ganz" => reset(&self.ui_dir, false).map_err(io)?,
                    "letzte" => reset(&self.ui_dir, true).map_err(io)?,
                    _ => {
                        reject(&self.ui_dir).map_err(io)?;
                        (self.emit)(BoardEvent::Remove {
                            id: "oberflaeche-entwurf".into(),
                        });
                        return Ok("Entwurf verworfen.".into());
                    }
                }
                (self.reload)();
                Ok("Zurückgesetzt. Die Oberfläche lädt gleich neu.".into())
            }
            "verhalten_anpassen" => {
                let mut list = rules(&self.memory);
                if let Some(n) = arg_i64(args, "entfernen") {
                    if n < 1 || n as usize > list.len() {
                        return Err(ToolError::new("Diese Nummer gibt es nicht."));
                    }
                    list.remove(n as usize - 1);
                } else if let Some(rule) = arg_str(args, "regel") {
                    if list.len() >= MAX_RULES {
                        return Err(ToolError::new(
                            "Zu viele Regeln. Fasse ähnliche zusammen oder entferne alte.",
                        ));
                    }
                    list.push(rule.chars().take(300).collect());
                }
                self.memory
                    .set_profile(RULES_KEY, &serde_json::to_string(&list).unwrap_or_default())
                    .map_err(ToolError::from)?;
                Ok(if list.is_empty() {
                    "Keine eigenen Regeln.".into()
                } else {
                    list.iter()
                        .enumerate()
                        .map(|(i, r)| format!("{}. {r}", i + 1))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            }
            "einstellung_aendern" => self.set_setting(args),
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }

    fn context(&self) -> String {
        let list = rules(&self.memory);
        let mut out = String::new();
        if !list.is_empty() {
            out.push_str("Deine eigenen Regeln (vom Nutzer gewünscht, haben Vorrang vor deinem Standardverhalten):\n");
            out.push_str(
                &list
                    .iter()
                    .map(|r| format!("- {r}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        if let Some(d) = active_dir(&self.ui_dir) {
            let basis = std::fs::read_to_string(d.join(BASIS)).unwrap_or_default();
            if basis.trim() != self.version {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&format!(
                    "Nova wurde aktualisiert (Version {}). Deine eigene Oberfläche beruht auf einer älteren Version \
                     und ist deshalb pausiert: Gerade läuft das Original. Biete dem Nutzer bei passender Gelegenheit \
                     kurz an, sein Aussehen auf die neue Version zu übertragen: Original (original=true) und deine \
                     Fassung mit oberflaeche_lesen vergleichen, sein Aussehen ins neue Original einbauen, nichts \
                     Neues weglassen, dann oberflaeche_fertig mit neuerungen_uebernommen=true.",
                    self.version
                ));
            }
        }
        if self.draft_dir().is_dir() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str("Es gibt einen noch nicht übernommenen Entwurf deiner Oberfläche.");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    struct T {
        _dir: tempfile::TempDir,
        p: SelfEditPlugin,
        events: Arc<Mutex<Vec<BoardEvent>>>,
        reloads: Arc<AtomicUsize>,
    }

    fn setup(auto: bool) -> T {
        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let e = events.clone();
        let reloads = Arc::new(AtomicUsize::new(0));
        let r = reloads.clone();
        let p = SelfEditPlugin {
            ui_dir: dir.path().join("oberflaeche"),
            bundled_files: vec!["index.html".into(), "style.css".into()],
            bundled: Arc::new(|f| match f {
                "index.html" => Some(b"<h1>Nova</h1>".to_vec()),
                "style.css" => Some(b"body { color: blue; }".to_vec()),
                _ => None,
            }),
            emit: Arc::new(move |ev| e.lock().unwrap().push(ev)),
            reload: Arc::new(move || {
                r.fetch_add(1, Ordering::SeqCst);
            }),
            memory: Memory::new(Db::in_memory().unwrap()),
            settings: Arc::new(RwLock::new(Settings {
                skills_auto_approve: auto,
                ..Default::default()
            })),
            settings_path: dir.path().join("settings.json"),
            version: "1.0".into(),
        };
        T {
            _dir: dir,
            p,
            events,
            reloads,
        }
    }

    fn served(t: &T, f: &str) -> String {
        String::from_utf8(serve(&t.p.ui_dir, &*t.p.bundled, f).unwrap()).unwrap()
    }

    #[test]
    fn ui_change_needs_approval_and_can_be_undone() {
        let t = setup(false);
        let p = &t.p;
        assert!(p
            .handle(
                "oberflaeche_aendern",
                &json!({"datei": "style.css", "ersetzungen": [{"alt": "nix", "neu": "x"}]})
            )
            .is_err());
        p.handle(
            "oberflaeche_aendern",
            &json!({"datei": "style.css", "ersetzungen": [{"alt": "blue", "neu": "red"}]}),
        )
        .unwrap();
        p.handle(
            "oberflaeche_aendern",
            &json!({"datei": "extra.js", "inhalt": "console.log(1)"}),
        )
        .unwrap();
        assert_eq!(
            p.handle("oberflaeche_lesen", &json!({"datei": "style.css"}))
                .unwrap(),
            "body { color: red; }"
        );
        // noch nicht übernommen: die App liefert weiter das Original
        assert_eq!(served(&t, "style.css"), "body { color: blue; }");
        p.handle("oberflaeche_fertig", &json!({"beschreibung": "Rot"}))
            .unwrap();
        assert!(
            matches!(&t.events.lock().unwrap()[0], BoardEvent::Show(c) if c.kind == "aenderung")
        );

        assert!(approve(&p.ui_dir).unwrap());
        assert_eq!(served(&t, "style.css"), "body { color: red; }");
        assert!(!p.context().contains("aktualisiert"));
        assert!(serve(&p.ui_dir, &*p.bundled, ".basis").is_none());
        assert_eq!(
            p.handle(
                "oberflaeche_lesen",
                &json!({"datei": "style.css", "original": true})
            )
            .unwrap(),
            "body { color: blue; }"
        );
        assert_eq!(served(&t, "index.html"), "<h1>Nova</h1>");
        assert_eq!(served(&t, "extra.js"), "console.log(1)");
        assert!(serve(&p.ui_dir, &*p.bundled, "../settings.json").is_none());

        // zweite Änderung, dann „letzte rückgängig“
        p.handle(
            "oberflaeche_aendern",
            &json!({"datei": "style.css", "ersetzungen": [{"alt": "red", "neu": "green"}]}),
        )
        .unwrap();
        approve(&p.ui_dir).unwrap();
        assert_eq!(served(&t, "style.css"), "body { color: green; }");
        p.handle("oberflaeche_zuruecksetzen", &json!({"wie": "letzte"}))
            .unwrap();
        assert_eq!(served(&t, "style.css"), "body { color: red; }");
        p.handle("oberflaeche_zuruecksetzen", &json!({"wie": "ganz"}))
            .unwrap();
        assert_eq!(served(&t, "style.css"), "body { color: blue; }");
        assert_eq!(t.reloads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn notices_outdated_custom_ui() {
        let mut t = setup(true);
        t.p.handle(
            "oberflaeche_aendern",
            &json!({"datei": "style.css", "inhalt": "x"}),
        )
        .unwrap();
        t.p.handle("oberflaeche_fertig", &json!({"beschreibung": "x"}))
            .unwrap();
        assert!(!t.p.context().contains("aktualisiert"));
        assert!(custom_current(&t.p.ui_dir, "1.0"));
        t.p.version = "1.1".into(); // Update installiert
        assert!(t.p.context().contains("aktualisiert"));
        // Das Fenster bekommt jetzt das Original, die Werkzeuge sehen weiter die eigene Fassung
        assert_eq!(serve_live(&t.p.ui_dir, "1.1", &*t.p.bundled, "style.css"), (t.p.bundled)("style.css"));
        assert_eq!(served(&t, "style.css"), "x");
        t.p.handle(
            "oberflaeche_aendern",
            &json!({"datei": "style.css", "inhalt": "y"}),
        )
        .unwrap();
        t.p.handle(
            "oberflaeche_fertig",
            &json!({"beschreibung": "x", "neuerungen_uebernommen": true}),
        )
        .unwrap();
        assert!(!t.p.context().contains("aktualisiert"));
    }

    #[test]
    fn auto_approve_reloads() {
        let t = setup(true);
        t.p.handle(
            "oberflaeche_aendern",
            &json!({"datei": "index.html", "inhalt": "<h1>Neu</h1>"}),
        )
        .unwrap();
        t.p.handle("oberflaeche_fertig", &json!({"beschreibung": "x"}))
            .unwrap();
        assert_eq!(served(&t, "index.html"), "<h1>Neu</h1>");
        assert_eq!(t.reloads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn rules_and_settings() {
        let t = setup(false);
        let p = &t.p;
        p.handle("verhalten_anpassen", &json!({"regel": "Sprich kürzer"}))
            .unwrap();
        p.handle("verhalten_anpassen", &json!({"regel": "Nenn mich Chef"}))
            .unwrap();
        assert!(p.context().contains("Nenn mich Chef"));
        p.handle("verhalten_anpassen", &json!({"entfernen": 1}))
            .unwrap();
        assert_eq!(rules(&p.memory), vec!["Nenn mich Chef".to_string()]);

        p.handle(
            "einstellung_aendern",
            &json!({"name": "water_interval_min", "wert": "30"}),
        )
        .unwrap();
        p.handle(
            "einstellung_aendern",
            &json!({"name": "computer_use", "wert": false}),
        )
        .unwrap();
        assert!(p
            .handle(
                "einstellung_aendern",
                &json!({"name": "anthropic_api_key", "wert": "x"})
            )
            .is_err());
        assert!(p
            .handle(
                "einstellung_aendern",
                &json!({"name": "effort", "wert": "max"})
            )
            .is_err());
        let s = Settings::load(&p.settings_path);
        assert_eq!(s.water_interval_min, 30);
        assert!(!s.computer_use);
        assert!(!valid_file("../x.js") && !valid_file("a/b.css") && valid_file("eyes-2.js"));
    }
}
