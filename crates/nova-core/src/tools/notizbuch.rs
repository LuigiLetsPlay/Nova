//! Notizbuch wie Obsidian (und Arbeitsdateien wie bei OpenClaw).
//!
//! Ein ganz normaler Ordner mit Markdown-Dateien, den er direkt in Obsidian als Tresor („Vault“) öffnen kann.
//! Nova schreibt und liest dort Notizen, verlinkt sie mit `[[Name]]`, findet Rückverweise und führt ein Tagebuch
//! (`Tagebuch/JJJJ-MM-TT.md`, wie die „Daily Notes“ in Obsidian).
//!
//! Dazu zwei Dateien, die er selbst bearbeiten kann (die Idee kommt von OpenClaw):
//! - `Nova/SEELE.md`: wie Nova sein soll – wird bei jeder Anfrage mitgeschickt.
//! - `Nova/HERZSCHLAG.md`: Prüfliste, die Nova alle 30 Minuten von selbst durchgeht (siehe `src-tauri/herzschlag.rs`).
//!
//! `Gedächtnis/*.md` ist eine Abschrift dessen, was Nova über ihn weiß (pro Thema eine Notiz); sie wird von Nova
//! neu geschrieben, das echte Gedächtnis bleibt die Datenbank.

use super::{arg_str, tool, Plugin, ToolError};
use crate::memory::Fact;
use chrono::{Local, NaiveDate};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

pub const SEELE: &str = "Nova/SEELE.md";
pub const HERZSCHLAG: &str = "Nova/HERZSCHLAG.md";
const MAX_NOTIZ: usize = 40_000;
const MAX_SEELE_KONTEXT: usize = 1200;

const SEELE_VORLAGE: &str = "# Seele\n\n\
Hier schreibst du rein, wie Nova sein soll. Nova liest das bei jeder Frage mit.\n\
Zeilen mit > oder # zählen nicht.\n\n\
<!-- Beispiele (das Minus am Anfang weglassen, damit es gilt):\n\
- Antworte kurz und locker, wie ein Kumpel.\n\
- Frag nicht nach, wenn etwas harmlos ist – mach einfach.\n\
-->\n";

const HERZSCHLAG_VORLAGE: &str = "# Herzschlag\n\n\
Nova geht diese Liste alle 30 Minuten von selbst durch und tut, was gerade fällig ist.\n\
Nur Zeilen mit einem Minus vorne zählen. Leer = Nova schaut nicht nach (kostet nichts).\n\n\
<!-- Beispiele (in eine eigene Zeile ohne <!-- schreiben):\n\
- Wenn ich eine wichtige E-Mail bekommen habe, sag es mir.\n\
- Jeden Abend um 22 Uhr: schreib ins Tagebuch, was wir heute gemacht haben.\n\
- Wenn Laufwerk C fast voll ist, warn mich.\n\
-->\n";

pub struct NotizbuchPlugin {
    /// Ordner aus den Einstellungen (`notizbuch_ordner`), leer = `standard`
    pub settings: Arc<RwLock<crate::settings::Settings>>,
    pub standard: PathBuf,
}

impl NotizbuchPlugin {
    pub fn ordner(&self) -> PathBuf {
        let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
        ordner_aus(&s.extra_text("notizbuch_ordner"), &self.standard)
    }
}

/// Der Notizbuch-Ordner: eingestellt oder Standard.
pub fn ordner_aus(eingestellt: &str, standard: &Path) -> PathBuf {
    let e = eingestellt.trim();
    if e.is_empty() {
        standard.to_path_buf()
    } else {
        PathBuf::from(e)
    }
}

/// Legt den Ordner mit SEELE/HERZSCHLAG-Vorlagen an (nur was fehlt) und einer `.obsidian`-Kennung nicht –
/// Obsidian legt die selbst an, wenn er den Ordner öffnet.
pub fn einrichten(ordner: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(ordner.join("Nova"))?;
    std::fs::create_dir_all(ordner.join("Tagebuch"))?;
    for (datei, vorlage) in [(SEELE, SEELE_VORLAGE), (HERZSCHLAG, HERZSCHLAG_VORLAGE)] {
        let p = ordner.join(datei);
        if !p.exists() {
            std::fs::write(p, vorlage)?;
        }
    }
    Ok(())
}

/// Ein Titel als sicherer relativer Pfad (Unterordner mit / erlaubt, nie `..` oder Laufwerke). Endet auf `.md`.
pub fn pfad_fuer(titel: &str) -> Option<PathBuf> {
    let t = titel.trim().trim_start_matches("[[").trim_end_matches("]]");
    let t = t.split('|').next().unwrap_or("").split('#').next().unwrap_or("").trim();
    let t = t.strip_suffix(".md").unwrap_or(t);
    let mut out = PathBuf::new();
    for teil in t.split(['/', '\\']) {
        if teil.trim() == ".." {
            return None;
        }
        let teil: String = teil
            .chars()
            .filter(|c| !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
            .collect();
        let teil = teil.trim().trim_end_matches('.').to_string();
        if teil.is_empty() || teil == "." {
            continue;
        }
        out.push(teil);
    }
    if out.as_os_str().is_empty() || out.components().count() > 4 {
        return None;
    }
    let name = out.file_name()?.to_string_lossy().to_string();
    out.set_file_name(format!("{name}.md"));
    Some(out)
}

/// Alle `[[Links]]` einer Notiz (nur der Name, ohne `|Anzeige` und `#Abschnitt`).
pub fn links(text: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(a) = rest.find("[[") {
        rest = &rest[a + 2..];
        let Some(e) = rest.find("]]") else { break };
        let ziel = rest[..e].split('|').next().unwrap_or("").split('#').next().unwrap_or("").trim();
        if !ziel.is_empty() && ziel.len() < 120 && !ziel.contains('\n') {
            out.insert(ziel.to_string());
        }
        rest = &rest[e + 2..];
    }
    out.into_iter().collect()
}

/// Name einer Notiz so, wie Obsidian sie verlinkt (Dateiname ohne `.md`).
fn notiz_name(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Alle Markdown-Dateien im Ordner (ohne versteckte Ordner wie `.obsidian`, höchstens 4 Ebenen, 5000 Dateien).
pub fn alle(ordner: &Path) -> Vec<PathBuf> {
    fn gehe(d: &Path, tiefe: usize, out: &mut Vec<PathBuf>) {
        if tiefe > 4 || out.len() >= 5000 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut eintraege: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        eintraege.sort();
        for p in eintraege {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                gehe(&p, tiefe + 1, out);
            } else if name.to_lowercase().ends_with(".md") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    gehe(ordner, 0, &mut out);
    out
}

/// Findet eine Notiz per Titel: erst genauer Pfad, sonst gleicher Name irgendwo im Ordner (wie Obsidian-Links).
pub fn finden(ordner: &Path, titel: &str) -> Option<PathBuf> {
    let rel = pfad_fuer(titel)?;
    let p = ordner.join(&rel);
    if p.is_file() {
        return Some(p);
    }
    let name = notiz_name(&rel).to_lowercase();
    alle(ordner).into_iter().find(|p| notiz_name(p).to_lowercase() == name)
}

/// Welche Notizen verlinken auf `name`?
pub fn rueckverweise(ordner: &Path, name: &str) -> Vec<String> {
    let ziel = name.to_lowercase();
    alle(ordner)
        .into_iter()
        .filter(|p| notiz_name(p).to_lowercase() != ziel)
        .filter(|p| {
            std::fs::read_to_string(p)
                .map(|t| links(&t).iter().any(|l| l.rsplit('/').next().unwrap_or(l).to_lowercase() == ziel))
                .unwrap_or(false)
        })
        .map(|p| notiz_name(&p))
        .collect()
}

/// Zeilen, die zählen: ohne Überschriften, Zitate, leere Zeilen und HTML-Kommentare.
pub fn gueltige_zeilen(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut im_kommentar = false;
    for z in text.lines() {
        let t = z.trim();
        if im_kommentar {
            if t.contains("-->") {
                im_kommentar = false;
            }
            continue;
        }
        if t.starts_with("<!--") {
            im_kommentar = !t.contains("-->");
            continue;
        }
        if t.is_empty() || t.starts_with('#') || t.starts_with('>') {
            continue;
        }
        out.push(t.to_string());
    }
    out
}

/// Was in HERZSCHLAG.md wirklich zu tun ist (nur Zeilen mit Minus oder Stern vorne).
pub fn herzschlag_aufgaben(text: &str) -> Vec<String> {
    gueltige_zeilen(text)
        .into_iter()
        .filter_map(|z| {
            z.strip_prefix("- ")
                .or_else(|| z.strip_prefix("* "))
                .map(|r| r.trim_start_matches("[ ] ").trim().to_string())
        })
        .filter(|z| !z.is_empty() && !z.starts_with("[x]"))
        .collect()
}

/// Text aus SEELE.md für den Kontext (gekürzt), leer wenn nichts Eigenes drinsteht.
pub fn seele_text(ordner: &Path) -> String {
    let roh = std::fs::read_to_string(ordner.join(SEELE)).unwrap_or_default();
    let z = gueltige_zeilen(&roh);
    // Die Vorlage selbst zählt nicht
    let z: Vec<String> = z
        .into_iter()
        .filter(|l| !l.starts_with("Hier schreibst du rein") && !l.starts_with("Zeilen mit"))
        .collect();
    let t = z.join("\n");
    t.chars().take(MAX_SEELE_KONTEXT).collect()
}

/// Schreibt das Gedächtnis als Notizen: `Gedächtnis/<Thema>.md`, jede mit Link auf ihn und auf die Übersicht.
/// Gibt die Zahl der geschriebenen Dateien zurück. Nur Dateien, deren Inhalt sich geändert hat, werden angefasst.
pub fn gedaechtnis_spiegeln(ordner: &Path, fakten: &[Fact], name: &str) -> std::io::Result<usize> {
    let dir = ordner.join("Gedächtnis");
    std::fs::create_dir_all(&dir)?;
    let mut themen: BTreeMap<String, Vec<&Fact>> = BTreeMap::new();
    for f in fakten {
        // Interne Einträge (fangen mit _ an) gehören nicht ins Notizbuch
        if f.category.starts_with('_') {
            continue;
        }
        let thema = pfad_fuer(if f.category.trim().is_empty() { "Allgemein" } else { &f.category })
            .map(|p| notiz_name(&p))
            .unwrap_or_else(|| "Allgemein".into());
        themen.entry(thema).or_default().push(f);
    }
    let mut geschrieben = 0;
    let mut uebersicht = format!(
        "# Was Nova über {name} weiß\n\n> Von Nova geschrieben – Änderungen hier werden überschrieben. Sag Nova lieber \
         „merk dir …“ oder „vergiss …“.\n\nVerknüpft mit [[{name}]].\n\n"
    );
    for (thema, liste) in &themen {
        let mut t = format!("# {thema}\n\n> Von Nova geschrieben. Gehört zu [[Gedächtnis]] und [[{name}]].\n\n");
        for f in liste {
            t.push_str(&format!("- {} <small>({})</small>\n", f.content.replace('\n', " "), f.created_at.get(..10).unwrap_or("")));
        }
        geschrieben += schreiben_wenn_neu(&dir.join(format!("{thema}.md")), &t)? as usize;
        uebersicht.push_str(&format!("- [[{thema}]] ({})\n", liste.len()));
    }
    geschrieben += schreiben_wenn_neu(&ordner.join("Gedächtnis.md"), &uebersicht)? as usize;
    let person = ordner.join(format!("{}.md", pfad_fuer(name).map(|p| notiz_name(&p)).unwrap_or_else(|| "Ich".into())));
    if !person.exists() {
        std::fs::write(&person, format!("# {name}\n\nDas bist du. Alles, was Nova über dich weiß: [[Gedächtnis]]\n"))?;
        geschrieben += 1;
    }
    Ok(geschrieben)
}

fn schreiben_wenn_neu(p: &Path, text: &str) -> std::io::Result<bool> {
    if std::fs::read_to_string(p).ok().as_deref() == Some(text) {
        return Ok(false);
    }
    std::fs::write(p, text)?;
    Ok(true)
}

/// Pfad der Tagebuch-Notiz eines Tages.
pub fn tagebuch_pfad(ordner: &Path, tag: NaiveDate) -> PathBuf {
    ordner.join("Tagebuch").join(format!("{}.md", tag.format("%Y-%m-%d")))
}

/// Hängt eine Zeile mit Uhrzeit an die Tagebuch-Notiz des Tages an (legt sie mit Überschrift an).
pub fn tagebuch_eintragen(ordner: &Path, jetzt: chrono::NaiveDateTime, text: &str) -> std::io::Result<PathBuf> {
    let p = tagebuch_pfad(ordner, jetzt.date());
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut alt = std::fs::read_to_string(&p).unwrap_or_default();
    if alt.is_empty() {
        alt = format!("# {}\n\n", jetzt.format("%d.%m.%Y"));
    } else if !alt.ends_with('\n') {
        alt.push('\n');
    }
    alt.push_str(&format!("- {} {}\n", jetzt.format("%H:%M"), text.trim().replace('\n', " ")));
    std::fs::write(&p, alt)?;
    Ok(p)
}

/// Sucht in allen Notizen (Titel und Text, ohne Groß/klein). Gibt pro Treffer Name + passende Zeile.
pub fn suchen(ordner: &Path, frage: &str, max: usize) -> Vec<(String, String)> {
    let woerter: Vec<String> = frage.to_lowercase().split_whitespace().filter(|w| w.len() > 1).map(String::from).collect();
    if woerter.is_empty() {
        return vec![];
    }
    let mut treffer: Vec<(usize, String, String)> = vec![];
    for p in alle(ordner) {
        let name = notiz_name(&p);
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        let klein = text.to_lowercase();
        let name_klein = name.to_lowercase();
        let punkte: usize = woerter
            .iter()
            .map(|w| klein.matches(w.as_str()).count().min(5) + if name_klein.contains(w.as_str()) { 5 } else { 0 })
            .sum();
        if punkte == 0 {
            continue;
        }
        let zeile = text
            .lines()
            .find(|z| {
                let z = z.to_lowercase();
                woerter.iter().any(|w| z.contains(w.as_str()))
            })
            .unwrap_or("")
            .trim()
            .chars()
            .take(160)
            .collect();
        treffer.push((punkte, name, zeile));
    }
    treffer.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    treffer.into_iter().take(max).map(|(_, n, z)| (n, z)).collect()
}

impl NotizbuchPlugin {
    fn bereit(&self) -> Result<PathBuf, ToolError> {
        let o = self.ordner();
        einrichten(&o).map_err(|e| ToolError::new(format!("Notizbuch-Ordner {} geht nicht: {e}", o.display())))?;
        Ok(o)
    }

    fn schreiben(&self, args: &Value) -> Result<String, ToolError> {
        let o = self.bereit()?;
        let titel = arg_str(args, "titel").ok_or_else(|| ToolError::new("titel fehlt"))?;
        let text = args.get("text").and_then(Value::as_str).unwrap_or("").trim_end();
        if text.chars().count() > MAX_NOTIZ {
            return Err(ToolError::new("Text zu lang – teil ihn auf mehrere Notizen auf und verlinke sie."));
        }
        let rel = pfad_fuer(titel).ok_or_else(|| ToolError::new("Ungültiger Titel"))?;
        let anhaengen = args.get("anhaengen").and_then(Value::as_bool).unwrap_or(false);
        // Gibt es die Notiz schon woanders im Ordner (gleicher Name)? Dann dort weiterschreiben.
        let p = finden(&o, titel).unwrap_or_else(|| o.join(&rel));
        if p.starts_with(o.join("Gedächtnis")) {
            return Err(ToolError::new("Die Gedächtnis-Notizen schreibt Nova selbst – nimm fakt_merken."));
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| ToolError::new(e.to_string()))?;
        }
        let neu = if anhaengen {
            let mut alt = std::fs::read_to_string(&p).unwrap_or_default();
            if !alt.is_empty() && !alt.ends_with('\n') {
                alt.push('\n');
            }
            alt + text + "\n"
        } else {
            format!("{text}\n")
        };
        let gab_es = p.exists();
        std::fs::write(&p, &neu).map_err(|e| ToolError::new(e.to_string()))?;
        let l = links(&neu);
        Ok(format!(
            "Notiz „{}“ {}{}",
            notiz_name(&p),
            if anhaengen && gab_es { "ergänzt" } else if gab_es { "überschrieben" } else { "angelegt" },
            if l.is_empty() { String::new() } else { format!(" (verlinkt: {})", l.join(", ")) }
        ))
    }

    fn lesen(&self, args: &Value) -> Result<String, ToolError> {
        let o = self.bereit()?;
        let titel = arg_str(args, "titel").ok_or_else(|| ToolError::new("titel fehlt"))?;
        let Some(p) = finden(&o, titel) else {
            let aehnlich: Vec<String> = suchen(&o, titel, 5).into_iter().map(|(n, _)| n).collect();
            return Ok(if aehnlich.is_empty() {
                format!("Keine Notiz „{titel}“.")
            } else {
                format!("Keine Notiz „{titel}“. Ähnlich: {}", aehnlich.join(", "))
            });
        };
        let text = std::fs::read_to_string(&p).map_err(|e| ToolError::new(e.to_string()))?;
        let name = notiz_name(&p);
        let rueck = rueckverweise(&o, &name);
        let kurz: String = text.chars().take(12_000).collect();
        Ok(format!(
            "{kurz}{}\n---\nRückverweise: {}",
            if kurz.len() < text.len() { "\n… (gekürzt)" } else { "" },
            if rueck.is_empty() { "keine".into() } else { rueck.join(", ") }
        ))
    }

    fn suche(&self, args: &Value) -> Result<String, ToolError> {
        let o = self.bereit()?;
        let frage = arg_str(args, "text").unwrap_or("");
        let t = suchen(&o, frage, 12);
        if t.is_empty() {
            return Ok(format!("Nichts zu „{frage}“ im Notizbuch."));
        }
        Ok(t.into_iter().map(|(n, z)| format!("- [[{n}]]: {z}")).collect::<Vec<_>>().join("\n"))
    }

    fn uebersicht(&self) -> Result<String, ToolError> {
        let o = self.bereit()?;
        let alle = alle(&o);
        let mut ordner: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in &alle {
            let rel = p.strip_prefix(&o).unwrap_or(p);
            let oben = rel.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            ordner.entry(if oben.is_empty() { "(oben)".into() } else { oben }).or_default().push(notiz_name(p));
        }
        let mut out = format!("Notizbuch {} – {} Notizen:\n", o.display(), alle.len());
        for (d, namen) in ordner {
            let n = namen.len();
            let zeig: Vec<String> = namen.into_iter().rev().take(15).collect();
            out.push_str(&format!("{d} ({n}): {}\n", zeig.join(", ")));
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Plugin for NotizbuchPlugin {
    fn name(&self) -> &str {
        "notizbuch"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "notiz_schreiben",
                "Schreibt eine Notiz in sein Notizbuch (Markdown-Ordner, den er in Obsidian öffnet). Verlinke \
                 verwandte Notizen mit [[Name]] (z. B. [[Steam]], [[Projekt Nova]]), damit ein Netz entsteht. \
                 Unterordner mit / im Titel (z. B. „Projekte/Nova“). anhaengen=true hängt unten an statt zu ersetzen.",
                json!({
                    "titel": {"type": "string"},
                    "text": {"type": "string", "description": "Markdown"},
                    "anhaengen": {"type": "boolean"}
                }),
                &["titel", "text"],
            ),
            tool(
                "notiz_lesen",
                "Liest eine Notiz aus seinem Notizbuch (per Titel wie bei einem [[Link]]) samt Rückverweisen.",
                json!({"titel": {"type": "string"}}),
                &["titel"],
            ),
            tool(
                "notizen_suchen",
                "Durchsucht alle Notizen in seinem Notizbuch (Titel und Text). Ohne text: Übersicht aller Notizen.",
                json!({"text": {"type": "string"}}),
                &[],
            ),
            tool(
                "tagebuch_eintragen",
                "Schreibt eine Zeile mit Uhrzeit in die heutige Tagebuch-Notiz (Tagebuch/JJJJ-MM-TT.md).",
                json!({"text": {"type": "string"}}),
                &["text"],
            ),
        ]
    }

    fn handle(&self, name: &str, args: &Value) -> Result<String, ToolError> {
        match name {
            "notiz_schreiben" => self.schreiben(args),
            "notiz_lesen" => self.lesen(args),
            "notizen_suchen" => {
                if arg_str(args, "text").is_some_and(|t| !t.trim().is_empty()) {
                    self.suche(args)
                } else {
                    self.uebersicht()
                }
            }
            "tagebuch_eintragen" => {
                let o = self.bereit()?;
                let text = arg_str(args, "text").ok_or_else(|| ToolError::new("text fehlt"))?;
                let p = tagebuch_eintragen(&o, Local::now().naive_local(), text).map_err(|e| ToolError::new(e.to_string()))?;
                Ok(format!("Im Tagebuch {} eingetragen.", notiz_name(&p)))
            }
            _ => Err(ToolError::new(format!("Unbekanntes Werkzeug {name}"))),
        }
    }

    fn context(&self) -> String {
        let o = self.ordner();
        let seele = seele_text(&o);
        let mut out = String::from(
            "Notizbuch (Obsidian-Ordner): Längeres, Pläne, Ideen, Anleitungen und Projekte gehören als Notiz dorthin \
             (notiz_schreiben mit [[Links]]); kurze Fakten über ihn weiter mit fakt_merken.",
        );
        if !seele.is_empty() {
            out.push_str(&format!("\nSo will er dich (aus seiner SEELE.md, hat Vorrang):\n{seele}"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-notizbuch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn titel_werden_sichere_pfade() {
        assert_eq!(pfad_fuer("Steam"), Some(PathBuf::from("Steam.md")));
        assert_eq!(pfad_fuer("[[Projekte/Nova|das Projekt]]"), Some(PathBuf::from("Projekte").join("Nova.md")));
        assert_eq!(pfad_fuer("Idee: Stream?"), Some(PathBuf::from("Idee Stream.md")));
        assert_eq!(pfad_fuer("../../Windows/x"), None);
        assert_eq!(pfad_fuer("C:\\Windows"), Some(PathBuf::from("C").join("Windows.md")));
        assert_eq!(pfad_fuer("   "), None);
    }

    #[test]
    fn links_und_rueckverweise() {
        assert_eq!(links("Siehe [[Steam]] und [[Projekte/Nova#Plan|Nova]], [[Steam]]"), vec!["Projekte/Nova", "Steam"]);
        let o = tmp("links");
        std::fs::write(o.join("Spiele.md"), "Ich spiele über [[Steam]].").unwrap();
        std::fs::create_dir_all(o.join("Projekte")).unwrap();
        std::fs::write(o.join("Projekte/Nova.md"), "Nova startet [[steam]] auch.").unwrap();
        std::fs::write(o.join("Steam.md"), "Spieleplattform").unwrap();
        assert_eq!(rueckverweise(&o, "Steam"), vec!["Nova", "Spiele"]);
        assert_eq!(finden(&o, "Nova"), Some(o.join("Projekte/Nova.md")));
        let t = suchen(&o, "steam", 5);
        assert_eq!(t[0].0, "Steam");
    }

    #[test]
    fn herzschlag_nur_echte_aufgaben() {
        let o = tmp("herz");
        einrichten(&o).unwrap();
        let vorlage = std::fs::read_to_string(o.join(HERZSCHLAG)).unwrap();
        assert!(herzschlag_aufgaben(&vorlage).is_empty(), "Vorlage darf nichts auslösen");
        assert!(seele_text(&o).is_empty(), "SEELE-Vorlage zählt nicht");
        let mit = format!("{vorlage}\n- Sag mir, wenn C voll ist\n- [x] erledigt\n* [ ] Mails prüfen\n");
        assert_eq!(herzschlag_aufgaben(&mit), vec!["Sag mir, wenn C voll ist", "Mails prüfen"]);
    }

    #[test]
    fn tagebuch_und_gedaechtnis() {
        let o = tmp("tage");
        let jetzt = chrono::NaiveDate::from_ymd_opt(2026, 12, 30).unwrap().and_hms_opt(10, 5, 0).unwrap();
        tagebuch_eintragen(&o, jetzt, "Nova-Notizbuch gebaut").unwrap();
        tagebuch_eintragen(&o, jetzt, "zweite Zeile").unwrap();
        let t = std::fs::read_to_string(o.join("Tagebuch/2026-12-30.md")).unwrap();
        assert_eq!(t, "# 30.12.2026\n\n- 10:05 Nova-Notizbuch gebaut\n- 10:05 zweite Zeile\n");
        let f = |c: &str, t: &str| Fact { id: 1, category: c.into(), content: t.into(), created_at: "2026-12-01T10:00:00".into() };
        let fakten = vec![f("Spiele", "mag Trackmania"), f("_intern", "geheim"), f("", "wohnt in Südtirol")];
        assert_eq!(gedaechtnis_spiegeln(&o, &fakten, "Varo").unwrap(), 4);
        assert!(std::fs::read_to_string(o.join("Gedächtnis/Spiele.md")).unwrap().contains("mag Trackmania"));
        assert!(!o.join("Gedächtnis/_intern.md").exists());
        assert!(std::fs::read_to_string(o.join("Gedächtnis.md")).unwrap().contains("[[Allgemein]] (1)"));
        // Nichts geändert → nichts geschrieben
        assert_eq!(gedaechtnis_spiegeln(&o, &fakten, "Varo").unwrap(), 0);
    }
}
