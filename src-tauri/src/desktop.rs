//! Überblick über den PC: Bildschirme und offene Fenster (Windows).
//!
//! Nova sieht damit, was läuft und was schon offen ist, holt Fenster nach vorne und wählt, auf welchem der
//! Bildschirme er mit Maus und Tastatur arbeitet. Das spart teure Screenshots.

use nova_core::tools::{arg_i64, tool, Plugin, ToolError};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub id: isize,
    pub title: String,
    pub app: String,
    /// Bildschirm-Nummer (1 = ganz links), 0 = unbekannt
    pub monitor: usize,
    pub foreground: bool,
    pub minimized: bool,
    /// Lage auf dem Schreibtisch: links, oben, rechts, unten (echte Bildschirm-Punkte)
    pub rect: (i32, i32, i32, i32),
}

/// Wo liegt ein Fenster im Bild seines Bildschirms? Als 0–1000 (links, oben, rechts, unten), auf das Bild begrenzt.
/// None, wenn es gar nicht auf diesem Bildschirm liegt.
pub fn im_raster(rect: (i32, i32, i32, i32), m: &MonitorInfo) -> Option<(i32, i32, i32, i32)> {
    let (b, h) = (m.width.max(1) as f64, m.height.max(1) as f64);
    let um = |v: i32, null: i32, max: f64| (((v - null) as f64 / max) * 1000.0).round().clamp(0.0, 1000.0) as i32;
    let r = (um(rect.0, m.x, b), um(rect.1, m.y, h), um(rect.2, m.x, b), um(rect.3, m.y, h));
    (r.2 - r.0 >= 20 && r.3 - r.1 >= 20).then_some(r)
}

/// Bildschirme, von links nach rechts sortiert.
pub fn monitors() -> Vec<MonitorInfo> {
    imp::monitors()
}

/// Der breiteste Bildschirm (Seitenverhältnis), wenn er deutlich breiter ist als üblich (z. B. 32:9), sonst None.
pub fn widest(list: &[MonitorInfo]) -> Option<&MonitorInfo> {
    list.iter()
        .filter(|m| m.height > 0)
        .max_by(|a, b| (a.width as f64 / a.height as f64).total_cmp(&(b.width as f64 / b.height as f64)))
        .filter(|m| m.width as f64 / m.height as f64 >= 2.0)
}

/// Nummer des Bildschirms (1-basiert), auf dem ein Punkt liegt.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn monitor_at(list: &[MonitorInfo], x: i32, y: i32) -> usize {
    list.iter()
        .position(|m| x >= m.x && y >= m.y && x < m.x + m.width as i32 && y < m.y + m.height as i32)
        .map(|i| i + 1)
        .unwrap_or(0)
}

/// Gewählter Bildschirm als Index in `monitors()`; 0 im Speicher = Hauptbildschirm.
pub fn selected_index(list: &[MonitorInfo], selected: usize) -> usize {
    if selected >= 1 && selected <= list.len() {
        selected - 1
    } else {
        list.iter().position(|m| m.primary).unwrap_or(0)
    }
}

pub struct DesktopPlugin {
    /// Bildschirm, auf dem Nova arbeitet (1-basiert, 0 = Hauptbildschirm). Geteilt mit der Bildschirmsteuerung.
    pub monitor: Arc<AtomicUsize>,
}

impl DesktopPlugin {
    fn overview(&self) -> String {
        let mons = monitors();
        let sel = selected_index(&mons, self.monitor.load(Ordering::SeqCst)) + 1;
        let mut out = String::from("Bildschirme:");
        for (i, m) in mons.iter().enumerate() {
            let mut tags = vec![];
            if m.primary {
                tags.push("Hauptbildschirm");
            }
            if i + 1 == sel {
                tags.push("hier arbeitest du gerade");
            }
            let pos = if i == 0 { "links" } else if i + 1 == mons.len() { "rechts" } else { "Mitte" };
            out.push_str(&format!("\n{}: {}x{} ({pos}){}", i + 1, m.width, m.height, if tags.is_empty() { String::new() } else { format!(" – {}", tags.join(", ")) }));
        }
        out.push_str("\n\nOffene Fenster (id | Programm | Bildschirm | Titel):");
        let wins = imp::windows(&mons);
        if wins.is_empty() {
            out.push_str("\n(keine gefunden)");
        }
        for w in wins.iter().take(40) {
            let mut flags = String::new();
            if w.foreground {
                flags.push_str(" [im Vordergrund]");
            }
            if w.minimized {
                flags.push_str(" [minimiert]");
            }
            let title: String = w.title.chars().take(80).collect();
            out.push_str(&format!("\n{} | {} | {} | {title}{flags}", w.id, w.app, w.monitor));
        }
        out
    }
}

impl Plugin for DesktopPlugin {
    fn name(&self) -> &str {
        "desktop"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "pc_ueberblick",
                "Zeigt die Bildschirme und alle offenen Fenster (Programm, Titel, auf welchem Bildschirm, was im \
                 Vordergrund ist). Billig und schnell: nutze das statt eines Screenshots, um zu sehen, was läuft \
                 und ob ein Programm schon offen ist.",
                json!({}),
                &[],
            ),
            tool(
                "fenster_aktivieren",
                "Holt ein offenes Fenster nach vorne (id aus pc_ueberblick) und arbeitet danach mit Maus und \
                 Tastatur auf dessen Bildschirm.",
                json!({"id": {"type": "integer"}}),
                &["id"],
            ),
            tool(
                "bildschirm_waehlen",
                "Wählt, auf welchem Bildschirm du mit Screenshot, Maus und Tastatur arbeitest (Nummer aus \
                 pc_ueberblick, 1 = ganz links).",
                json!({"nr": {"type": "integer"}}),
                &["nr"],
            ),
            tool(
                "fenster_anordnen",
                "Legt ein Programmfenster auf einen Bildschirm und Bereich, ohne Maus (z. B. OBS links unten auf \
                 Bildschirm 2). programm = Name aus pc_ueberblick (Teilwort reicht) oder id.",
                json!({
                    "programm": {"type": "string"},
                    "id": {"type": "integer"},
                    "bildschirm": {"type": "integer"},
                    "bereich": {"type": "string", "enum": AREAS}
                }),
                &["bildschirm", "bereich"],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        match tool {
            "pc_ueberblick" => Ok(self.overview()),
            "bildschirm_waehlen" => {
                let n = arg_i64(args, "nr").unwrap_or(0);
                let count = monitors().len() as i64;
                if n < 1 || n > count {
                    return Err(ToolError::new(format!("Es gibt die Bildschirme 1 bis {count}.")));
                }
                self.monitor.store(n as usize, Ordering::SeqCst);
                Ok(format!("Du arbeitest jetzt auf Bildschirm {n}."))
            }
            "fenster_aktivieren" => {
                let id = arg_i64(args, "id").ok_or_else(|| ToolError::new("id fehlt"))? as isize;
                let mons = monitors();
                let win = imp::windows(&mons)
                    .into_iter()
                    .find(|w| w.id == id)
                    .ok_or_else(|| ToolError::new("Dieses Fenster gibt es nicht mehr. Hol dir mit pc_ueberblick die aktuelle Liste."))?;
                imp::activate(id)?;
                if win.monitor > 0 {
                    self.monitor.store(win.monitor, Ordering::SeqCst);
                }
                Ok(format!("{} ist vorne (Bildschirm {}).", win.app, win.monitor))
            }
            "fenster_anordnen" => {
                let nr = arg_i64(args, "bildschirm").unwrap_or(0).max(0) as usize;
                let bereich = args["bereich"].as_str().unwrap_or("ganz");
                let target = match (arg_i64(args, "id"), args["programm"].as_str()) {
                    (Some(id), _) => Target::Id(id as isize),
                    (None, Some(p)) => Target::App(p.to_string()),
                    _ => return Err(ToolError::new("programm oder id fehlt")),
                };
                place(target, nr, bereich).map_err(ToolError::new)
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }
}

/// Bereiche, in die Nova ein Fenster legen kann.
pub const AREAS: &[&str] = &[
    "ganz", "links", "rechts", "oben", "unten", "links-oben", "links-unten", "rechts-oben", "rechts-unten",
];

/// Rechteck (x, y, Breite, Höhe) eines Bereichs innerhalb der Arbeitsfläche eines Bildschirms.
pub fn area_rect(work: (i32, i32, i32, i32), bereich: &str) -> Option<(i32, i32, i32, i32)> {
    let (x, y, w, h) = work;
    let b = bereich.to_lowercase().replace([' ', '_'], "-");
    let (hw, hh) = (w / 2, h / 2);
    Some(match b.as_str() {
        "ganz" | "voll" | "vollbild" => (x, y, w, h),
        "links" => (x, y, hw, h),
        "rechts" => (x + hw, y, w - hw, h),
        "oben" => (x, y, w, hh),
        "unten" => (x, y + hh, w, h - hh),
        "links-oben" | "oben-links" => (x, y, hw, hh),
        "links-unten" | "unten-links" => (x, y + hh, hw, h - hh),
        "rechts-oben" | "oben-rechts" => (x + hw, y, w - hw, hh),
        "rechts-unten" | "unten-rechts" => (x + hw, y + hh, w - hw, h - hh),
        _ => return None,
    })
}

pub enum Target {
    Id(isize),
    App(String),
}

/// Legt ein Fenster auf Bildschirm `nr` (1 = ganz links) in den Bereich.
pub fn place(target: Target, nr: usize, bereich: &str) -> Result<String, String> {
    let mons = monitors();
    if nr < 1 || nr > mons.len() {
        return Err(format!("Es gibt die Bildschirme 1 bis {}.", mons.len()));
    }
    let wins = imp::windows(&mons);
    let win = match &target {
        Target::Id(id) => wins.iter().find(|w| w.id == *id),
        Target::App(name) => {
            let n = name.to_lowercase();
            wins.iter()
                .find(|w| w.app.to_lowercase() == n)
                .or_else(|| wins.iter().find(|w| w.app.to_lowercase().contains(&n) || w.title.to_lowercase().contains(&n)))
        }
    }
    .ok_or("Das Fenster ist nicht offen.")?;
    let m = &mons[nr - 1];
    let work = imp::work_area(m);
    let rect = area_rect(work, bereich).ok_or_else(|| format!("Unbekannter Bereich: {bereich}"))?;
    imp::move_window(win.id, rect)?;
    Ok(format!("{} liegt jetzt auf Bildschirm {nr} ({bereich}).", win.app))
}

/// Die Bildschirme in der Form, mit der `nova_core::hand` rechnet.
pub fn schirme() -> Vec<nova_core::hand::Schirm> {
    monitors().iter().map(|m| nova_core::hand::Schirm { x: m.x, y: m.y, b: m.width, h: m.height, haupt: m.primary }).collect()
}

/// Sucht ein offenes Fenster über Programmnamen oder Titel. Leerer Name = das vordere Fenster (nie Nova selbst).
pub fn fenster_suchen(name: &str, nova: isize) -> Result<WindowInfo, String> {
    let mons = monitors();
    let wins: Vec<WindowInfo> = imp::windows(&mons).into_iter().filter(|w| w.id != nova).collect();
    let n = name.trim().to_lowercase();
    let n = n.trim_start_matches("das ").trim_start_matches("den ").trim_start_matches("die ").trim_end_matches(" fenster").trim();
    let fund = if n.is_empty() || matches!(n, "fenster" | "es" | "das" | "dieses" | "vordere" | "aktuelle") {
        wins.iter().find(|w| w.foreground)
    } else {
        wins.iter()
            .find(|w| w.app.to_lowercase() == n)
            .or_else(|| wins.iter().find(|w| w.app.to_lowercase().contains(n)))
            .or_else(|| wins.iter().find(|w| w.title.to_lowercase().contains(n)))
            // „Google Chrome“ → chrome, „Datei Explorer“ → explorer
            .or_else(|| wins.iter().find(|w| n.split_whitespace().any(|t| t.len() >= 4 && (w.app.to_lowercase().contains(t) || w.title.to_lowercase().contains(t)))))
    };
    fund.cloned().ok_or_else(|| {
        let mut offen: Vec<String> = wins.iter().map(|w| w.app.clone()).collect();
        offen.sort();
        offen.dedup();
        if n.is_empty() {
            "Vorne ist gerade kein Fenster.".to_string()
        } else {
            format!("Von „{}“ ist kein Fenster offen (vielleicht nur im Infobereich: dann erst mit pc_oeffnen öffnen). Offen sind: {}.", name.trim(), offen.join(", "))
        }
    })
}

/// Passt ein offenes Fenster zu dem Programm, das er öffnen will? Streng: Programmname enthält den Wunsch, oder der
/// Fenstertitel IST der Wunsch bzw. endet darauf („Unbenannt - Paint“). Ein Wort mitten im Titel (ein Browser-Tab
/// „Word lernen“) zählt nicht.
pub fn passt_zum_programm(app: &str, titel: &str, wunsch: &str) -> bool {
    let n = wunsch.trim().to_lowercase();
    if n.chars().count() < 3 {
        return false;
    }
    let (app, titel) = (app.to_lowercase(), titel.trim().to_lowercase());
    let dicht = n.replace([' ', '-'], "");
    app.contains(&n) || app.contains(&dicht) || titel == n || titel.ends_with(&format!(" {n}")) || titel.ends_with(&format!("-{n}"))
}

/// Ist das Programm schon offen? Dann dieses Fenster (das vorderste davon), statt ein zweites zu starten.
pub fn schon_offen(wunsch: &str, nova: isize) -> Option<WindowInfo> {
    imp::windows(&monitors()).into_iter().find(|w| w.id != nova && passt_zum_programm(&w.app, &w.title, wunsch))
}

/// Wartet, bis ein Fenster weg ist (höchstens `ms`).
fn warte_weg(id: isize, ms: u64) -> bool {
    let bis = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        if !imp::exists(id) {
            return true;
        }
        if std::time::Instant::now() >= bis {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
}

/// Schließt ein Fenster und bringt es zu Ende: Fragt das Programm, ob gespeichert werden soll, drückt Nova den Knopf,
/// den er genannt hat (`wahl`). Hat er nichts dazu gesagt, fragt Nova ihn – weggeworfen wird nie von allein.
fn fenster_schliessen(win: &WindowInfo, wahl: nova_core::rueckfrage::Wahl) -> Result<String, String> {
    use nova_core::rueckfrage::{finden, Wahl};
    let app = &win.app;
    // Die Rückfrage sitzt im Fenster selbst oder in einem kleinen Fenster, das ihm gehört
    let fenster = || {
        let mut f = vec![win.id];
        f.extend(imp::owned(win.id));
        f
    };
    let frage_da = || finden(&crate::hintergrund::knopf_namen(fenster())).is_some();
    // Steht die Rückfrage schon da (er antwortet gerade darauf)? Dann nicht noch einmal schließen.
    let mut gefragt = wahl != Wahl::Fragen && frage_da();
    if !gefragt {
        imp::close(win.id)?;
        // Die meisten Fenster sind sofort weg. Bleibt es, alle 300 ms nachsehen, ob es etwas fragt.
        let anfang = std::time::Instant::now();
        loop {
            if warte_weg(win.id, 300) {
                return Ok(format!("{app} ist zu."));
            }
            if frage_da() {
                gefragt = true;
                break;
            }
            if anfang.elapsed() > std::time::Duration::from_millis(2500) {
                break;
            }
        }
    }
    if !gefragt {
        return Ok(format!("{app} ist noch offen und schließt nicht von allein. Vermutlich fragt es etwas: schau hin (pc_schauen) oder sag ihm das."));
    }
    if wahl == Wahl::Fragen {
        return Ok(format!("{app} ist noch offen und fragt, ob es speichern soll. Speichern oder verwerfen?"));
    }
    let gedrueckt = crate::hintergrund::knopf_waehlen(fenster(), 1500, move |namen| finden(namen).and_then(|f| f.knopf(wahl)));
    let knopf = match gedrueckt {
        Ok(k) => k,
        Err(e) => return Ok(format!("{app} fragt nach dem Speichern, aber ich konnte den Knopf nicht drücken ({e}). Schau hin (pc_schauen) und drück ihn mit pc_element.")),
    };
    Ok(match wahl {
        Wahl::Abbrechen => format!("{app} bleibt offen (ich habe „{knopf}“ gedrückt)."),
        Wahl::Verwerfen if warte_weg(win.id, 2500) => format!("{app} ist zu, ohne zu speichern."),
        Wahl::Sichern if warte_weg(win.id, 2500) => format!("{app} ist gespeichert und zu."),
        Wahl::Sichern => format!("{app} will noch wissen, wohin es speichern soll: Das Speichern-Fenster ist offen. Frag ihn nach dem Namen oder schau hin (pc_schauen)."),
        _ => format!("Ich habe „{knopf}“ gedrückt, aber {app} ist noch offen. Schau hin (pc_schauen)."),
    })
}

/// Bewegt ein Fenster direkt über Windows, ohne Maus: auf einen Bildschirm legen, groß/klein machen, nach vorne
/// holen, schließen. `bildschirm`: „haupt“, „zweit“, „links“, „mitte“, „rechts“, „hochformat“ oder Nummer.
/// Prüft danach, ob es wirklich dort liegt, und gibt (Satz, Bildschirm-Nummer) zurück.
pub fn fenster_tun(fenster: &str, aktion: &str, bildschirm: &str, bereich: &str, nova: isize) -> Result<(String, usize), String> {
    let win = fenster_suchen(fenster, nova)?;
    let mons = monitors();
    let schirme = schirme();
    match aktion {
        "maximieren" => {
            imp::maximize(win.id, true);
            let _ = imp::activate(win.id);
            Ok((format!("{} ist jetzt groß.", win.app), win.monitor))
        }
        "minimieren" => {
            imp::maximize(win.id, false);
            Ok((format!("{} ist jetzt unten in der Taskleiste.", win.app), win.monitor))
        }
        "kleiner" | "groesser" | "normal" => {
            // Maximierte Fenster erst wieder „normal“ machen, dann um die Mitte herum skalieren
            let ziel = if bildschirm.trim().is_empty() { None } else { nova_core::hand::bildschirm_finden(bildschirm, &schirme) };
            let nr = ziel.unwrap_or(win.monitor.max(1));
            let m = mons.get(nr - 1).ok_or("Der Bildschirm des Fensters ist nicht zu finden.")?;
            let (ax, ay, ab, ah) = imp::work_area(m);
            let (l, o, r, u) = win.rect;
            // Ein maximiertes Fenster startet von der ganzen Arbeitsfläche
            let voll = (r - l) >= ab - 4 && (u - o) >= ah - 4;
            let (b, h) = if voll { (ab, ah) } else { (r - l, u - o) };
            let f = match aktion {
                "kleiner" => 0.7,
                "groesser" => 1.35,
                _ => if voll { 0.7 } else { 1.0 },
            };
            let (nb, nh) = (((b as f64 * f) as i32).clamp(520.min(ab), ab), ((h as f64 * f) as i32).clamp(360.min(ah), ah));
            let (mx, my) = if voll || ziel.is_some_and(|z| z != win.monitor) { (ax + ab / 2, ay + ah / 2) } else { ((l + r) / 2, (o + u) / 2) };
            let mut nx = (mx - nb / 2).clamp(ax, ax + ab - nb);
            let mut ny = (my - nh / 2).clamp(ay, ay + ah - nh);
            // „kleiner und nach oben“: an die gewünschte Seite rücken
            let wo = bereich.to_lowercase();
            if wo.contains("oben") {
                ny = ay;
            } else if wo.contains("unten") {
                ny = ay + ah - nh;
            }
            if wo.contains("links") {
                nx = ax;
            } else if wo.contains("rechts") {
                nx = ax + ab - nb;
            }
            imp::move_window(win.id, (nx, ny, nb, nh))?;
            let _ = imp::activate(win.id);
            std::thread::sleep(std::time::Duration::from_millis(120));
            let wort = match aktion {
                "kleiner" => "kleiner",
                "groesser" => "größer",
                _ => "wieder ein normales Fenster",
            };
            Ok((format!("{} ist jetzt {wort} ({nb}x{nh} Punkte auf Bildschirm {nr}).", win.app), nr))
        }
        "schliessen" | "schliessen_verwerfen" | "schliessen_speichern" | "schliessen_abbrechen" => {
            let wahl = nova_core::rueckfrage::Wahl::aus_aktion(aktion).unwrap_or(nova_core::rueckfrage::Wahl::Fragen);
            Ok((fenster_schliessen(&win, wahl)?, win.monitor))
        }
        "vorne" => {
            imp::activate(win.id).map_err(|e| e.to_string())?;
            Ok((format!("{} ist jetzt vorne (Bildschirm {}).", win.app, win.monitor), win.monitor))
        }
        _ => {
            let nr = if bildschirm.trim().is_empty() {
                win.monitor.max(1)
            } else {
                nova_core::hand::bildschirm_finden(bildschirm, &schirme)
                    .ok_or_else(|| format!("Den Bildschirm „{}“ gibt es nicht. {}", bildschirm.trim(), nova_core::hand::bildschirme_text(&schirme)))?
            };
            let m = mons.get(nr - 1).ok_or("Diesen Bildschirm gibt es nicht.")?;
            let bereich = if bereich.trim().is_empty() { "ganz" } else { bereich.trim() };
            let rect = area_rect(imp::work_area(m), bereich).ok_or_else(|| format!("Den Bereich „{bereich}“ kenne ich nicht ({}).", AREAS.join(", ")))?;
            imp::move_window(win.id, rect)?;
            if matches!(bereich, "ganz" | "voll" | "vollbild") {
                imp::maximize(win.id, true);
            }
            let _ = imp::activate(win.id);
            std::thread::sleep(std::time::Duration::from_millis(120));
            let jetzt = imp::window_monitor(win.id, &mons);
            if jetzt != nr {
                return Err(format!(
                    "Windows hat {} nicht verschoben: Es liegt weiter auf Bildschirm {jetzt}. (Läuft das Programm als Administrator oder im Vollbild? Dann lässt es sich nicht bewegen.)",
                    win.app
                ));
            }
            let haupt = if m.primary { ", dein Hauptbildschirm" } else { "" };
            let wo = if matches!(bereich, "ganz" | "voll" | "vollbild") { String::new() } else { format!(", {bereich}") };
            Ok((format!("{} liegt jetzt auf Bildschirm {nr}{haupt}{wo}. Geprüft: Es ist wirklich dort.", win.app), nr))
        }
    }
}

/// Fenster und Programme für den Stream-Assistenten.
pub struct WinFenster;

impl nova_core::tools::obs::Fenster for WinFenster {
    fn starten(&self, ziel: &str, args: &[&str]) -> Result<(), String> {
        if ziel.contains("://") {
            return open::that_detached(ziel).map_err(|e| e.to_string());
        }
        let mut cmd = std::process::Command::new(ziel);
        cmd.args(args);
        if let Some(dir) = std::path::Path::new(ziel).parent().filter(|p| p.is_dir()) {
            cmd.current_dir(dir); // OBS findet seine Dateien nur aus dem eigenen Ordner
        }
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn laeuft(&self, programm: &str) -> bool {
        let n = programm.to_lowercase();
        imp::windows(&monitors()).iter().any(|w| w.app.to_lowercase().contains(&n))
    }

    fn platzieren(&self, programm: &str, bildschirm: usize, bereich: &str) -> Result<String, String> {
        place(Target::App(programm.to_string()), bildschirm, bereich)
    }
}

#[cfg(windows)]
pub mod imp {
    use super::{monitor_at, MonitorInfo, WindowInfo};
    use nova_core::tools::ToolError;
    use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, GWL_EXSTYLE, GW_OWNER,
        SW_RESTORE, WS_EX_TOOLWINDOW,
    };

    pub fn monitors() -> Vec<MonitorInfo> {
        let mut list: Vec<MonitorInfo> = xcap::Monitor::all()
            .unwrap_or_default()
            .iter()
            .filter_map(|m| {
                Some(MonitorInfo {
                    x: m.x().ok()?,
                    y: m.y().ok()?,
                    width: m.width().ok()?,
                    height: m.height().ok()?,
                    primary: m.is_primary().unwrap_or(false),
                })
            })
            .collect();
        list.sort_by_key(|m| (m.x, m.y));
        list
    }

    pub fn foreground() -> isize {
        unsafe { GetForegroundWindow() as isize }
    }

    /// Fenster nach vorne holen (minimierte werden wiederhergestellt).
    pub fn activate(id: isize) -> Result<(), ToolError> {
        let hwnd = id as HWND;
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            if SetForegroundWindow(hwnd) == 0 {
                // Windows lässt Hintergrund-Programme nur nach einer Tastatureingabe nach vorne: kurz Alt tippen.
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MENU};
                crate::leerlauf::eigene_eingabe(true);
                keybd_event(VK_MENU as u8, 0, 0, 0);
                keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
                crate::leerlauf::eigene_eingabe(false);
                if SetForegroundWindow(hwnd) == 0 {
                    return Err(ToolError::new("Windows hat das Fenster nicht nach vorne gelassen."));
                }
            }
        }
        Ok(())
    }

    /// Fenster ohne es zu aktivieren wieder anzeigen (z.B. Nova nach dem Steuern).
    pub fn show_no_activate(id: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE;
        unsafe {
            ShowWindow(id as HWND, SW_SHOWNOACTIVATE);
        }
    }

    /// Fenster groß (`true`) oder klein in die Taskleiste (`false`) machen.
    pub fn maximize(id: isize, gross: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, SW_MINIMIZE};
        unsafe {
            ShowWindow(id as HWND, if gross { SW_MAXIMIZE } else { SW_MINIMIZE });
        }
    }

    /// Bittet das Fenster, sich zu schließen (wie ein Klick auf das X: Das Programm darf noch nach dem Speichern fragen).
    pub fn close(id: isize) -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        if unsafe { PostMessageW(id as HWND, WM_CLOSE, 0, 0) } == 0 {
            return Err("Windows hat das Schließen nicht angenommen.".into());
        }
        Ok(())
    }

    /// Gibt es das Fenster noch (sichtbar)?
    pub fn exists(id: isize) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
        unsafe { IsWindow(id as HWND) != 0 && IsWindowVisible(id as HWND) != 0 }
    }

    /// Sichtbare Fenster, die diesem Fenster gehören (Rückfragen wie „Speichern?“ sind oft eigene kleine Fenster).
    pub fn owned(id: isize) -> Vec<isize> {
        let mut handles: Vec<HWND> = Vec::new();
        unsafe { EnumWindows(Some(collect), &mut handles as *mut _ as LPARAM) };
        handles
            .into_iter()
            .filter(|&h| unsafe {
                if h as isize == id || IsWindowVisible(h) == 0 {
                    return false;
                }
                // bis zu drei Stufen hoch: Rückfrage → Dialog → Fenster
                let mut besitzer = GetWindow(h, GW_OWNER);
                for _ in 0..3 {
                    if besitzer.is_null() {
                        return false;
                    }
                    if besitzer as isize == id {
                        return true;
                    }
                    besitzer = GetWindow(besitzer, GW_OWNER);
                }
                false
            })
            .map(|h| h as isize)
            .collect()
    }

    /// Arbeitsfläche eines Bildschirms (ohne Taskleiste).
    pub fn work_area(m: &MonitorInfo) -> (i32, i32, i32, i32) {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: m.x + m.width as i32 / 2, y: m.y + m.height as i32 / 2 }, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut info) != 0 {
                let r = info.rcWork;
                return (r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
        }
        (m.x, m.y, m.width as i32, m.height as i32)
    }

    /// Verschiebt ein Fenster (maximierte werden vorher normal gemacht, sonst ignoriert Windows die Größe).
    pub fn move_window(id: isize, (x, y, w, h): (i32, i32, i32, i32)) -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsZoomed, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOWNORMAL};
        let hwnd = id as HWND;
        unsafe {
            if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
                ShowWindow(hwnd, SW_SHOWNORMAL);
            }
            if SetWindowPos(hwnd, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) == 0 {
                return Err("Windows hat das Fenster nicht verschoben.".into());
            }
        }
        Ok(())
    }

    pub fn window_monitor(id: isize, mons: &[MonitorInfo]) -> usize {
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(id as HWND, &mut r) };
        monitor_at(mons, (r.left + r.right) / 2, (r.top + r.bottom) / 2)
    }

    fn app_name(hwnd: HWND) -> String {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return String::from("?");
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return String::from("?");
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().unwrap_or(&path).trim_end_matches(".exe").trim_end_matches(".EXE").to_string()
    }

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let list = &mut *(lparam as *mut Vec<HWND>);
        list.push(hwnd);
        1
    }

    pub fn windows(mons: &[MonitorInfo]) -> Vec<WindowInfo> {
        let mut handles: Vec<HWND> = Vec::new();
        unsafe { EnumWindows(Some(collect), &mut handles as *mut _ as LPARAM) };
        let fg = unsafe { GetForegroundWindow() };
        let mut out = Vec::new();
        for hwnd in handles {
            unsafe {
                if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
                    continue;
                }
                if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
                    continue;
                }
                let mut cloaked = 0u32;
                DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut _ as *mut _, 4);
                if cloaked != 0 {
                    continue;
                }
                let len = GetWindowTextLengthW(hwnd);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len as usize + 1];
                let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                if title == "Program Manager" || title == "Nova steuert" {
                    continue;
                }
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetWindowRect(hwnd, &mut r);
                out.push(WindowInfo {
                    id: hwnd as isize,
                    title,
                    app: app_name(hwnd),
                    monitor: window_monitor(hwnd as isize, mons),
                    foreground: hwnd == fg,
                    minimized: IsIconic(hwnd) != 0,
                    rect: (r.left, r.top, r.right, r.bottom),
                });
            }
        }
        out
    }
}

#[cfg(not(windows))]
pub mod imp {
    use super::{MonitorInfo, WindowInfo};
    use nova_core::tools::ToolError;

    pub fn monitors() -> Vec<MonitorInfo> {
        vec![]
    }
    pub fn foreground() -> isize {
        0
    }
    pub fn activate(_: isize) -> Result<(), ToolError> {
        Err(ToolError::new("Nur unter Windows."))
    }
    pub fn show_no_activate(_: isize) {}
    pub fn maximize(_: isize, _: bool) {}
    pub fn close(_: isize) -> Result<(), String> {
        Err("Nur unter Windows.".into())
    }
    pub fn exists(_: isize) -> bool {
        false
    }
    pub fn owned(_: isize) -> Vec<isize> {
        vec![]
    }
    pub fn work_area(m: &MonitorInfo) -> (i32, i32, i32, i32) {
        (m.x, m.y, m.width as i32, m.height as i32)
    }
    pub fn move_window(_: isize, _: (i32, i32, i32, i32)) -> Result<(), String> {
        Err("Nur unter Windows.".into())
    }
    pub fn window_monitor(_: isize, _: &[MonitorInfo]) -> usize {
        0
    }
    pub fn windows(_: &[MonitorInfo]) -> Vec<WindowInfo> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_lookup() {
        let m = |x, primary| MonitorInfo { x, y: 0, width: 1920, height: 1080, primary };
        let list = vec![m(-1920, false), m(0, true), m(1920, false)];
        assert_eq!(monitor_at(&list, -5, 10), 1);
        assert_eq!(monitor_at(&list, 100, 10), 2);
        assert_eq!(monitor_at(&list, 3000, 10), 3);
        assert_eq!(monitor_at(&list, 9000, 10), 0);
        assert_eq!(selected_index(&list, 0), 1); // Hauptbildschirm
        assert_eq!(selected_index(&list, 3), 2);
        assert_eq!(selected_index(&list, 7), 1);
    }

    #[test]
    fn offenes_programm_wird_erkannt() {
        assert!(passt_zum_programm("mspaint", "Unbenannt - Paint", "Paint"));
        assert!(passt_zum_programm("ApplicationFrameHost", "Rechner", "rechner"));
        assert!(passt_zum_programm("chrome", "YouTube - Google Chrome", "Google Chrome"));
        assert!(passt_zum_programm("Spotify", "Drake - One Dance", "spotify"));
        assert!(passt_zum_programm("obs64", "OBS 31.0 - Profil: Stream", "OBS"));
        assert!(!passt_zum_programm("chrome", "Word lernen in 10 Minuten - YouTube - Google Chrome", "Word"));
        assert!(!passt_zum_programm("explorer", "Downloads", "Paint"));
        assert!(!passt_zum_programm("chrome", "x", "ch"), "zu kurz");
    }

    #[test]
    fn fenster_lage_im_bild() {
        let m = MonitorInfo { x: 1920, y: 0, width: 2560, height: 1440, primary: true };
        assert_eq!(im_raster((1920, 0, 4480, 1440), &m), Some((0, 0, 1000, 1000)));
        assert_eq!(im_raster((2560, 360, 3840, 1080), &m), Some((250, 250, 750, 750)));
        // maximiert ragt es 8 Punkte über den Rand: wird aufs Bild begrenzt
        assert_eq!(im_raster((1912, -8, 4488, 1408), &m), Some((0, 0, 1000, 978)));
        assert_eq!(im_raster((0, 0, 1900, 1000), &m), None, "liegt auf einem anderen Bildschirm");
    }

    #[test]
    fn areas() {
        let work = (1920, 0, 1920, 1040);
        assert_eq!(area_rect(work, "links-unten"), Some((1920, 520, 960, 520)));
        assert_eq!(area_rect(work, "Rechts Oben"), Some((2880, 0, 960, 520)));
        assert_eq!(area_rect(work, "ganz"), Some(work));
        assert_eq!(area_rect(work, "mitte"), None);
        assert_eq!(AREAS.iter().filter(|a| area_rect(work, a).is_none()).count(), 0);
    }
}
