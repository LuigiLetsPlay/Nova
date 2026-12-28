//! Das Finanz-Cockpit in Nova: Seine Zahlen liegen nur auf seinem PC (`cockpit.json` im Nova-Ordner).
//!
//! Der Speicher ist einfach: `{ sammlung: { id: daten } }` – z. B. `expenses`, `income`, `trades`, `settings/main`.
//! Das Cockpit-Fenster und Novas Werkzeuge lesen und schreiben dieselbe Datei. Geschrieben wird immer erst in eine
//! Nebendatei und dann umbenannt, damit ein Absturz mitten im Schreiben nie die Zahlen zerstört.
//!
//! `finanzen.json` ist die fertige Auswertung, die das Cockpit selbst berechnet und für Nova ablegt.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Ein Schreiber zur Zeit (Cockpit-Fenster und Nova können gleichzeitig kommen).
static SPERRE: Mutex<()> = Mutex::new(());

fn datei(dir: &Path) -> PathBuf {
    dir.join("cockpit.json")
}

fn speichern(pfad: &Path, v: &Value) -> Result<(), String> {
    let tmp = pfad.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, pfad).map_err(|e| e.to_string())
}

/// Der ganze Speicher. Gibt es die Datei noch nicht, ist er leer.
pub fn lesen(dir: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(datei(dir)) {
        Ok(t) => serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|e| format!("cockpit.json ist beschädigt: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.to_string()),
    }
}

fn teil_ok(t: &str) -> bool {
    !t.is_empty() && t.len() <= 80 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// „expenses“ → (expenses, None); „expenses/abc“ → (expenses, Some(abc)).
fn pfad_teile(pfad: &str) -> Result<(String, Option<String>), String> {
    let t: Vec<&str> = pfad.split('/').filter(|x| !x.is_empty()).collect();
    match t.as_slice() {
        [s] if teil_ok(s) => Ok((s.to_string(), None)),
        [s, id] if teil_ok(s) && teil_ok(id) => Ok((s.to_string(), Some(id.to_string()))),
        _ => Err(format!("Ungültiger Pfad: {pfad}")),
    }
}

fn neue_id() -> String {
    const Z: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut b = [0u8; 20];
    // Zufall aus der Uhr + einem Zähler reicht hier: Die Kennung muss nur eindeutig sein, nicht geheim
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
        ^ N.fetch_add(0x9E37_79B9_7F4A_7C15, std::sync::atomic::Ordering::Relaxed).rotate_left(17);
    for c in &mut b {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *c = Z[(x % Z.len() as u64) as usize];
    }
    String::from_utf8_lossy(&b).to_string()
}

/// Schreibt in den Speicher: `add` (neue Kennung), `set` (ersetzen), `update` (Felder ändern), `delete`.
/// Gibt die Kennung des Eintrags zurück.
pub fn schreiben(dir: &Path, op: &str, pfad: &str, daten: &Value) -> Result<String, String> {
    let _g = SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    let (sammlung, id) = pfad_teile(pfad)?;
    let mut stand = lesen(dir)?;
    if !stand.is_object() {
        stand = json!({});
    }
    let alle = stand.as_object_mut().expect("Objekt");
    let s = alle.entry(sammlung).or_insert_with(|| json!({}));
    if !s.is_object() {
        *s = json!({});
    }
    let s = s.as_object_mut().expect("Objekt");
    let id = match (op, id) {
        ("add", None) => {
            let id = neue_id();
            s.insert(id.clone(), daten.clone());
            id
        }
        ("set", Some(id)) => {
            s.insert(id.clone(), daten.clone());
            id
        }
        ("update", Some(id)) => {
            let alt = s.get_mut(&id).and_then(Value::as_object_mut).ok_or("Eintrag gibt es nicht (mehr).")?;
            for (k, v) in daten.as_object().cloned().unwrap_or_default() {
                alt.insert(k, v);
            }
            id
        }
        ("delete", Some(id)) => {
            s.remove(&id).ok_or("Eintrag gibt es nicht (mehr).")?;
            id
        }
        ("add" | "set" | "update" | "delete", _) => return Err(format!("Ungültiger Pfad: {pfad}")),
        _ => return Err(format!("Unbekannte Aktion {op}")),
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    speichern(&datei(dir), &stand)?;
    Ok(id)
}

/// Das Cockpit legt seine fertige Auswertung (Zahlen, Rat, Diagramme) für Nova ab.
pub fn auswertung_speichern(dir: &Path, daten: &Value) -> Result<(), String> {
    let mut d = daten.clone();
    let o = d.as_object_mut().ok_or("Keine Cockpit-Daten")?;
    o.insert("quelle".into(), json!("nova-cockpit"));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    speichern(&dir.join("finanzen.json"), &d)
}

/// Die zuletzt abgelegte Auswertung (für Novas Antworten und die Finanz-Ansicht auf der Bühne).
pub fn auswertung(dir: &Path) -> Result<Value, String> {
    let t = std::fs::read_to_string(dir.join("finanzen.json")).map_err(|_| "Keine Cockpit-Daten".to_string())?;
    serde_json::from_str(t.trim_start_matches('\u{feff}')).map_err(|_| "Keine Cockpit-Daten".to_string())
}

/// Für die Bühne: Diagramme + Auswertung + Stand.
pub fn ansicht(dir: &Path) -> Result<Value, String> {
    let d = auswertung(dir)?;
    Ok(json!({"ansicht": d["ansicht"], "auswertung": d["auswertung"], "erstellt": d["erstellt"]}))
}

/// Macht aus einer Export-Datei des Claude-Cockpits (`Nova-Finanzen.json`) den Speicher. Gibt (Speicher, Buchungen) zurück.
pub fn aus_export(export: &Value) -> Result<(Value, usize), String> {
    if export["nova_finanzen"].is_null() || !export["expenses"].is_array() {
        return Err("Das ist keine Cockpit-Datei.".into());
    }
    let mut stand = Map::new();
    let mut buchungen = 0;
    for s in ["income", "expenses", "trades"] {
        let mut m = Map::new();
        for e in export[s].as_array().cloned().unwrap_or_default() {
            let id = e["id"].as_str().filter(|i| teil_ok(i)).map(str::to_string).unwrap_or_else(neue_id);
            let mut e = e;
            if let Some(o) = e.as_object_mut() {
                o.remove("id");
            }
            m.insert(id, e);
        }
        if s == "expenses" {
            buchungen = m.len();
        }
        stand.insert(s.into(), Value::Object(m));
    }
    if export["settings"].is_object() {
        stand.insert("settings".into(), json!({"main": export["settings"]}));
    }
    Ok((Value::Object(stand), buchungen))
}

/// Übernimmt die neueste `Nova-Finanzen.json` (Downloads oder Nova-Ordner im Benutzerordner).
/// Der bisherige Stand wird vorher als `cockpit.vorher-<Zeit>.json` gesichert.
pub fn uebernehmen(dir: &Path, benutzer: &Path) -> Result<String, String> {
    let mut neueste: Option<(std::time::SystemTime, PathBuf)> = None;
    for ordner in [benutzer.join("Downloads"), benutzer.join("Nova"), dir.to_path_buf()] {
        for e in std::fs::read_dir(&ordner).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            // „Nova-Finanzen.json“, „Nova-Finanzen (2).json“ …
            if !(name.starts_with("Nova-Finanzen") && name.ends_with(".json")) {
                continue;
            }
            let Ok(zeit) = e.metadata().and_then(|m| m.modified()) else { continue };
            if neueste.as_ref().is_none_or(|(z, _)| zeit > *z) {
                neueste = Some((zeit, e.path()));
            }
        }
    }
    let Some((_, pfad)) = neueste else {
        return Err("Keine Cockpit-Datei gefunden. Im Claude-Cockpit oben „An Nova geben“ klicken und speichern.".into());
    };
    let text = std::fs::read_to_string(&pfad).map_err(|e| e.to_string())?;
    let export: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| "Die Cockpit-Datei ist nicht lesbar.".to_string())?;
    let (neu, buchungen) = aus_export(&export)?;
    let _g = SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let ziel = datei(dir);
    let gesichert = ziel.is_file();
    if gesichert {
        let sicherung = dir.join(format!("cockpit.vorher-{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S")));
        std::fs::copy(&ziel, sicherung).map_err(|e| format!("Sicherung ging nicht, nichts übernommen: {e}"))?;
    }
    speichern(&ziel, &neu)?;
    Ok(format!(
        "Übernommen: {buchungen} Buchungen aus deinem Claude-Cockpit.{}",
        if gesichert { " Der vorherige Stand ist gesichert." } else { "" }
    ))
}

/// Legt ein Bild (Lohnzettel, Kontoauszug) im Nova-Ordner ab und gibt seine Kennung zurück.
pub fn bild_speichern(dir: &Path, bytes: &[u8], typ: &str) -> Result<String, String> {
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return Err("Bild ist leer oder zu groß (höchstens 20 MB).".into());
    }
    let endung = if typ.contains("png") {
        "png"
    } else if typ.contains("pdf") {
        "pdf"
    } else {
        "jpg"
    };
    let ordner = dir.join("cockpit_bilder");
    std::fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let id = neue_id();
    std::fs::write(ordner.join(format!("{id}.{endung}")), bytes).map_err(|e| e.to_string())?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-cockpit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn speicher_wie_im_cockpit() {
        let d = ordner("speicher");
        assert_eq!(lesen(&d).unwrap(), json!({}));
        let id = schreiben(&d, "add", "expenses", &json!({"amount": 12.5, "cat": "lebensmittel"})).unwrap();
        assert_eq!(id.len(), 20);
        assert_ne!(id, schreiben(&d, "add", "expenses", &json!({"amount": 1})).unwrap());
        schreiben(&d, "update", &format!("expenses/{id}"), &json!({"note": "Pizza"})).unwrap();
        schreiben(&d, "set", "settings/main", &json!({"budgets": {"abos": 50}})).unwrap();
        let s = lesen(&d).unwrap();
        assert_eq!(s["expenses"][&id], json!({"amount": 12.5, "cat": "lebensmittel", "note": "Pizza"}));
        assert_eq!(s["settings"]["main"]["budgets"]["abos"], 50);
        schreiben(&d, "delete", &format!("expenses/{id}"), &Value::Null).unwrap();
        assert!(lesen(&d).unwrap()["expenses"].get(&id).is_none());
        // Fehler verändern nichts
        assert!(schreiben(&d, "update", "expenses/gibtsnicht", &json!({})).unwrap_err().contains("gibt es nicht"));
        assert!(schreiben(&d, "delete", "expenses/gibtsnicht", &Value::Null).is_err());
        assert!(schreiben(&d, "set", "../x/y", &json!({})).unwrap_err().contains("Ungültiger Pfad"));
        assert!(schreiben(&d, "add", "expenses/abc", &json!({})).is_err());
        assert!(schreiben(&d, "leeren", "expenses", &json!({})).unwrap_err().contains("Unbekannte Aktion"));
        assert_eq!(lesen(&d).unwrap()["expenses"].as_object().unwrap().len(), 1);
        assert!(!d.join("cockpit.json.tmp").exists());
    }

    #[test]
    fn auswertung_und_ansicht() {
        let d = ordner("auswertung");
        assert_eq!(ansicht(&d).unwrap_err(), "Keine Cockpit-Daten");
        auswertung_speichern(&d, &json!({"nova_finanzen": 1, "erstellt": "2026-12-28T10:00:00Z", "ansicht": {"dial": "<svg/>"}, "auswertung": {"monat": "2026-12"}})).unwrap();
        let a = ansicht(&d).unwrap();
        assert_eq!(a["ansicht"]["dial"], "<svg/>");
        assert_eq!(a["auswertung"]["monat"], "2026-12");
        assert_eq!(auswertung(&d).unwrap()["quelle"], "nova-cockpit");
        assert!(auswertung_speichern(&d, &json!("kaputt")).is_err());
    }

    #[test]
    fn uebernahme_sichert_den_alten_stand() {
        let d = ordner("uebernahme");
        let benutzer = ordner("benutzer");
        assert!(uebernehmen(&d, &benutzer).unwrap_err().contains("Keine Cockpit-Datei"));
        std::fs::create_dir_all(benutzer.join("Downloads")).unwrap();
        let export = json!({"nova_finanzen": 1, "settings": {"budgets": {"abos": 40}},
            "income": [{"id": "i1", "month": "2026-12", "net": 1600}],
            "expenses": [{"id": "e1", "amount": 9.99, "cat": "abos"}, {"amount": 20, "cat": "shopping"}], "trades": []});
        std::fs::write(benutzer.join("Downloads").join("Nova-Finanzen (2).json"), export.to_string()).unwrap();
        // Erstes Mal: nichts zu sichern
        let t = uebernehmen(&d, &benutzer).unwrap();
        assert!(t.starts_with("Übernommen: 2 Buchungen") && !t.contains("gesichert"));
        let s = lesen(&d).unwrap();
        assert_eq!(s["expenses"]["e1"], json!({"amount": 9.99, "cat": "abos"}));
        assert_eq!(s["income"]["i1"]["net"], 1600);
        assert_eq!(s["settings"]["main"]["budgets"]["abos"], 40);
        // Zweites Mal: alter Stand bleibt als Sicherung liegen
        schreiben(&d, "add", "expenses", &json!({"amount": 5})).unwrap();
        assert!(uebernehmen(&d, &benutzer).unwrap().contains("Der vorherige Stand ist gesichert."));
        let sicherungen: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("cockpit.vorher-")).collect();
        assert_eq!(sicherungen.len(), 1);
        let alt: Value = serde_json::from_str(&std::fs::read_to_string(sicherungen[0].path()).unwrap()).unwrap();
        assert_eq!(alt["expenses"].as_object().unwrap().len(), 3);
        // Fremde Datei wird abgelehnt, der Stand bleibt
        std::fs::write(benutzer.join("Downloads").join("Nova-Finanzen (9).json"), "{\"x\":1}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let f = std::fs::File::options().append(true).open(benutzer.join("Downloads").join("Nova-Finanzen (9).json")).unwrap();
        f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        assert!(uebernehmen(&d, &benutzer).unwrap_err().contains("keine Cockpit-Datei"));
        assert_eq!(lesen(&d).unwrap()["expenses"].as_object().unwrap().len(), 2);
    }

    #[test]
    fn bilder_werden_abgelegt() {
        let d = ordner("bilder");
        let id = bild_speichern(&d, b"\x89PNG....", "image/png").unwrap();
        assert!(d.join("cockpit_bilder").join(format!("{id}.png")).is_file());
        assert!(bild_speichern(&d, b"", "image/png").is_err());
    }
}
