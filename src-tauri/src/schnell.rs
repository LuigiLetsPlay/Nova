//! Der schnelle Weg: Dinge, die Nova sofort selbst erledigt, ohne erst eine KI zu fragen.
//!
//! Das ist der Kern des „Skydive-Tempos“: Sagt er „öffne Steam“, „Pause“ oder „lauter“, erkennt die Oberfläche das
//! in Millisekunden und ruft direkt einen dieser Befehle auf. Erst wenn es mehr braucht (mehrere Schritte, etwas
//! im Programm bedienen), übernimmt das Gehirn – und bekommt gesagt, was schon erledigt ist.

use crate::AppState;
use nova_core::programme::{self, Programm};
use nova_core::tools::skills::{PowerShell, ScriptRunner};
use nova_core::tools::{arg_str, tool, Plugin, ToolError};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;
use tauri::State;

// ---------------------------------------------------------------------------------------------------------------
// Programme öffnen
// ---------------------------------------------------------------------------------------------------------------

/// Store-Apps und alles andere aus dem Startmenü (teuer zu holen, darum gemerkt).
static START_APPS: Mutex<Option<Vec<Programm>>> = Mutex::new(None);

fn start_apps_laden() -> Vec<Programm> {
    let out = PowerShell
        .run("Get-StartApps | Select-Object Name, AppID | ConvertTo-Json -Compress", "{}", Duration::from_secs(15))
        .unwrap_or_default();
    programme::aus_startapps(&out)
}

/// Beim Start im Hintergrund vorwärmen, damit das erste „öffne …“ schon schnell ist.
pub fn vorwaermen() {
    std::thread::spawn(|| {
        let l = start_apps_laden();
        *START_APPS.lock().unwrap_or_else(|e| e.into_inner()) = Some(l);
    });
}

fn start_apps(neu: bool) -> Vec<Programm> {
    let mut g = START_APPS.lock().unwrap_or_else(|e| e.into_inner());
    if neu || g.is_none() {
        *g = Some(start_apps_laden());
    }
    g.clone().unwrap_or_default()
}

fn starten(p: &Programm) -> Result<(), String> {
    if p.ziel.starts_with("shell:") {
        std::process::Command::new("explorer.exe").arg(&p.ziel).spawn().map(|_| ()).map_err(|e| e.to_string())
    } else if std::path::Path::new(&p.ziel).extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        let mut cmd = std::process::Command::new(&p.ziel);
        if let Some(dir) = std::path::Path::new(&p.ziel).parent().filter(|d| d.is_dir()) {
            cmd.current_dir(dir);
        }
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    } else {
        open::that_detached(&p.ziel).map_err(|e| e.to_string())
    }
}

/// Sucht das Programm (eigene Liste aus den Einstellungen, Startmenü, Store-Apps) und startet es.
pub fn oeffnen(apps: &std::collections::BTreeMap<String, String>, wunsch: &str) -> Result<String, String> {
    let wunsch = wunsch.trim();
    if wunsch.is_empty() || wunsch.len() > 80 {
        return Err("Welches Programm?".into());
    }
    let eigene: Vec<Programm> = apps.iter().map(|(n, z)| Programm { name: n.clone(), ziel: z.clone() }).collect();
    let lnk = programme::sammeln(&programme::startmenue_ordner());
    let treffer = programme::beste(wunsch, &eigene)
        .or_else(|| programme::beste(wunsch, &lnk))
        .cloned()
        .or_else(|| programme::beste(wunsch, &start_apps(false)).cloned())
        // Vielleicht gerade erst installiert: Liste einmal frisch holen
        .or_else(|| programme::beste(wunsch, &start_apps(true)).cloned());
    let Some(p) = treffer else {
        return Err(format!("Ich finde kein Programm namens „{wunsch}“ auf diesem PC."));
    };
    starten(&p)?;
    Ok(p.name)
}

/// Öffnen und nachsehen: Ist das Fenster wirklich da? (Name, Satz für ihn, geprüft)
/// Nicht gesehen heißt ehrlich „startet gerade“. Dann schaut Nova im Hintergrund noch 25 Sekunden weiter und sagt von
/// selbst Bescheid, falls es doch nicht aufgeht.
pub fn oeffnen_geprueft(apps: &std::collections::BTreeMap<String, String>, wunsch: &str) -> Result<(String, String, bool), String> {
    use nova_core::nachpruefen::{augen, warte_auf_programm};
    let Some(a) = augen() else {
        let n = oeffnen(apps, wunsch)?;
        return Ok((n.clone(), format!("{n} wird gestartet."), false));
    };
    let vorher = a.fenster().unwrap_or_default();
    let n = oeffnen(apps, wunsch)?;
    let suche = if n.chars().count() >= 3 { n.clone() } else { wunsch.to_string() };
    if let Some(f) = warte_auf_programm(a.as_ref(), &suche, &vorher, 3000).or_else(|| {
        // Startmenü-Name und Wunsch können verschieden sein („Rechner“ ↔ „Calculator“): den Wunsch auch probieren
        a.fenster().and_then(|l| l.into_iter().find(|f| nova_core::nachpruefen::fenster_passt(f, wunsch)))
    }) {
        protokoll("werkzeug", &format!("Nachgeprüft: {n} ist offen (Fenster „{}“)", f.titel.chars().take(60).collect::<String>()));
        return Ok((n.clone(), format!("{n} ist offen."), true));
    }
    let (name, w) = (n.clone(), wunsch.to_string());
    std::thread::spawn(move || {
        if warte_auf_programm(a.as_ref(), &name, &vorher, 25_000).is_some()
            || a.fenster().is_some_and(|l| l.iter().any(|f| nova_core::nachpruefen::fenster_passt(f, &w)))
        {
            protokoll("werkzeug", &format!("Nachgeprüft: {name} ist jetzt offen (hat etwas gedauert)"));
        } else {
            crate::nachpruefung::nachmelden(&format!("{name} ist leider nicht aufgegangen – ich sehe kein Fenster davon."));
        }
    });
    Ok((n.clone(), format!("{n} startet gerade, das Fenster ist aber noch nicht zu sehen."), false))
}

#[derive(Serialize)]
pub struct OeffnenAntwort {
    ok: bool,
    name: String,
    text: String,
    /// Ein kurzer, wahrer Satz, den Nova so sagen kann (nur bei Musik gesetzt)
    #[serde(skip_serializing_if = "String::is_empty")]
    sagen: String,
    /// Nova hat nachgesehen: Das Fenster ist wirklich da
    geprueft: bool,
}

#[tauri::command]
pub async fn programm_oeffnen(state: State<'_, AppState>, name: String) -> Result<OeffnenAntwort, String> {
    let apps = state.settings().apps;
    let wunsch = name.clone();
    let r = tokio::task::spawn_blocking(move || oeffnen_geprueft(&apps, &wunsch)).await.map_err(|e| e.to_string())?;
    Ok(match r {
        Ok((n, text, geprueft)) => {
            protokoll("werkzeug", &format!("Geöffnet: {n} (ohne KI, {})", if geprueft { "nachgeprüft" } else { "noch nicht zu sehen" }));
            OeffnenAntwort { ok: true, text, name: n, sagen: String::new(), geprueft }
        }
        Err(e) => OeffnenAntwort { ok: false, name, text: e, sagen: String::new(), geprueft: false },
    })
}

/// Dasselbe als Werkzeug fürs Gehirn (für „öffne X und mach dann Y“).
pub struct SchnellPlugin {
    pub settings: std::sync::Arc<std::sync::RwLock<nova_core::settings::Settings>>,
}

impl Plugin for SchnellPlugin {
    fn name(&self) -> &str {
        "schnell"
    }

    fn tools(&self) -> Vec<Value> {
        vec![tool(
            "programm_oeffnen",
            "Öffnet irgendein installiertes Programm oder eine App sofort über das Startmenü (ohne Maus, ohne \
             Bildschirmfoto). Immer ZUERST das hier nehmen, wenn etwas geöffnet werden soll – nie den Bildschirm dafür \
             bedienen. name = so wie er es sagt, z. B. „Steam“, „Epic Games“, „Rechner“.",
            json!({"name": {"type": "string"}}),
            &["name"],
        )]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        if tool != "programm_oeffnen" {
            return Err(ToolError::new(format!("Unbekannt: {tool}")));
        }
        let apps = self.settings.read().unwrap_or_else(|e| e.into_inner()).apps.clone();
        oeffnen_geprueft(&apps, arg_str(args, "name").unwrap_or(""))
            .map(|(_, text, geprueft)| {
                if geprueft {
                    format!("GEPRÜFT: {text} (Fenster nachgesehen)")
                } else {
                    format!("NICHT GEPRÜFT: {text} Sag ihm ehrlich, dass es gerade startet – nicht, dass es offen ist.")
                }
            })
            .map_err(ToolError::new)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Medientasten
// ---------------------------------------------------------------------------------------------------------------

/// Welche Tasten für welchen Befehl: (Zusatztasten, Taste, Standard-Anzahl).
fn tasten(befehl: &str) -> Option<(&'static [u8], u8, u32)> {
    const STRG_UMSCHALT: &[u8] = &[0x11, 0x10];
    Some(match befehl {
        "playpause" => (&[], 0xB3, 1),
        "weiter" => (&[], 0xB0, 1),
        "zurueck" => (&[], 0xB1, 1),
        "stopp" => (&[], 0xB2, 1),
        "lauter" => (&[], 0xAF, 3),
        "leiser" => (&[], 0xAE, 3),
        "stumm" => (&[], 0xAD, 1),
        // In Discord so belegt (steht in den Einstellungen): Strg+Umschalt+F9 / F10
        "discord_mute" => (STRG_UMSCHALT, 0x78, 1),
        "discord_taub" => (STRG_UMSCHALT, 0x79, 1),
        _ => return None,
    })
}

/// `mal` aus der Oberfläche: Zahl, oder true = „viel“.
fn anzahl(mal: Option<&Value>, standard: u32) -> u32 {
    match mal {
        Some(Value::Bool(true)) => standard * 3,
        Some(Value::Number(n)) => n.as_u64().unwrap_or(standard as u64).clamp(1, 25) as u32,
        _ => standard,
    }
}

#[cfg(windows)]
fn druecken(zusatz: &[u8], taste: u8, mal: u32) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
    crate::leerlauf::eigene_eingabe(true);
    unsafe {
        for _ in 0..mal {
            for z in zusatz {
                keybd_event(*z, 0, 0, 0);
            }
            keybd_event(taste, 0, 0, 0);
            keybd_event(taste, 0, KEYEVENTF_KEYUP, 0);
            for z in zusatz.iter().rev() {
                keybd_event(*z, 0, KEYEVENTF_KEYUP, 0);
            }
        }
    }
    crate::leerlauf::eigene_eingabe(false);
}

#[cfg(not(windows))]
fn druecken(_: &[u8], _: u8, _: u32) {}

#[tauri::command]
pub fn medientaste(taste: String, mal: Option<Value>) -> Result<(), String> {
    let (zusatz, vk, standard) = tasten(&taste).ok_or_else(|| format!("Unbekannte Taste: {taste}"))?;
    druecken(zusatz, vk, anzahl(mal.as_ref(), standard));
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Protokoll „Was macht Nova?“
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Serialize)]
pub struct Eintrag {
    zeit: String,
    art: String,
    text: String,
}

static PROTOKOLL: Mutex<VecDeque<Eintrag>> = Mutex::new(VecDeque::new());

pub fn protokoll(art: &str, text: &str) {
    let mut p = PROTOKOLL.lock().unwrap_or_else(|e| e.into_inner());
    p.push_front(Eintrag {
        zeit: chrono::Local::now().format("%H:%M:%S").to_string(),
        art: art.into(),
        text: text.chars().take(300).collect(),
    });
    p.truncate(200);
}

#[tauri::command]
pub fn log_ereignis(text: String) {
    protokoll("info", &text);
}

#[tauri::command]
pub fn ki_protokoll() -> Vec<Eintrag> {
    PROTOKOLL.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Schnellbefehle: ein Werkzeug direkt ausführen, ohne dass die KI es auswählen muss
// ---------------------------------------------------------------------------------------------------------------

/// Nur diese Werkzeuge darf die Oberfläche direkt auslösen (alles Dinge, die er gerade selbst gesagt hat).
pub const SCHNELL_ERLAUBT: [&str; 9] = [
    "chat_nachricht_loeschen",
    "chat_anpinnen",
    "chat_moderieren",
    "stream_chat_schreiben",
    "stream_info_setzen",
    "stream_chat_lesen",
    "auftrag_merken",
    "auftraege_zeigen",
    "auftrag_loeschen",
];

#[tauri::command]
pub async fn schnellbefehl(state: State<'_, AppState>, name: String, args: Value) -> Result<String, String> {
    if !SCHNELL_ERLAUBT.contains(&name.as_str()) {
        return Err(format!("„{name}“ geht nicht als Schnellbefehl."));
    }
    let brain = state.brain.clone();
    let (text, fehler) = brain.registry().call(&name, &args).await;
    protokoll(if fehler { "fehler" } else { "werkzeug" }, &format!("{name}: {text}"));
    if fehler {
        Err(text)
    } else {
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasten_und_anzahl() {
        assert_eq!(tasten("playpause").unwrap().1, 0xB3);
        assert_eq!(tasten("discord_mute").unwrap().0.len(), 2);
        assert!(tasten("format_c").is_none());
        assert_eq!(anzahl(None, 3), 3);
        assert_eq!(anzahl(Some(&json!(true)), 3), 9);
        assert_eq!(anzahl(Some(&json!(false)), 3), 3);
        assert_eq!(anzahl(Some(&json!(500)), 1), 25);
    }

    #[test]
    fn protokoll_neueste_zuerst() {
        protokoll("info", "eins");
        protokoll("werkzeug", "zwei");
        let l = ki_protokoll();
        assert_eq!(l[0].text, "zwei");
        assert!(l.len() <= 200);
    }

    #[test]
    fn unbekanntes_programm_wird_ehrlich_gemeldet() {
        let apps = Default::default();
        // Unter Linux gibt es kein Startmenü: nichts gefunden, klare Meldung
        if !cfg!(windows) {
            assert!(oeffnen(&apps, "gibtesnicht123").unwrap_err().contains("gibtesnicht123"));
        }
        assert!(oeffnen(&apps, "").is_err());
    }
}

// ---------- Programme im Hintergrund bedienen (agent-desktop) ----------

#[cfg(windows)]
const AGENT_DESKTOP: &[u8] = include_bytes!("../werkzeuge/agent-desktop.exe");
#[cfg(not(windows))]
const AGENT_DESKTOP: &[u8] = &[];

static DESKTOP: std::sync::OnceLock<std::sync::Arc<nova_core::tools::desktop::DesktopPlugin>> = std::sync::OnceLock::new();

/// Legt das mitgelieferte agent-desktop in den Datenordner (nur wenn es fehlt oder eine andere Fassung ist)
/// und baut das Werkzeug dazu.
pub fn desktop_plugin(data_dir: &std::path::Path) -> std::sync::Arc<nova_core::tools::desktop::DesktopPlugin> {
    use nova_core::tools::desktop::{AgentDesktop, DesktopPlugin};
    let ordner = data_dir.join("werkzeuge");
    let exe = ordner.join("agent-desktop.exe");
    let passt = std::fs::metadata(&exe).map(|m| m.len() == AGENT_DESKTOP.len() as u64).unwrap_or(false);
    if !AGENT_DESKTOP.is_empty() && !passt {
        let _ = std::fs::create_dir_all(&ordner);
        if let Err(e) = std::fs::write(&exe, AGENT_DESKTOP) {
            protokoll("fehler", &format!("agent-desktop ließ sich nicht ablegen: {e}"));
        }
    }
    let plugin = std::sync::Arc::new(
        DesktopPlugin::new(
            std::sync::Arc::new(AgentDesktop { exe }),
            std::sync::Arc::new(|adresse: &str| open::that_detached(adresse).map_err(|e| e.to_string())),
        )
        // Musik: Nova sieht in Windows nach, was wirklich läuft, und drückt den passenden Knopf selbst
        .mit_musik(nova_core::tools::desktop::MusikHaken {
            laeuft: std::sync::Arc::new(crate::medien::laeuft),
            starten: std::sync::Arc::new(crate::medien::spotify_starten),
            geduld: std::time::Duration::from_millis(4000),
        }),
    );
    let _ = DESKTOP.set(plugin.clone());
    plugin
}

/// „Spiel X“ ohne KI-Runde: Spotify-Suche öffnen, den passenden Treffer starten und nachsehen, was wirklich läuft.
/// `ok` heißt: geprüft läuft das Gewünschte oder etwas Neues. `sagen` ist der wahre Satz dazu.
#[tauri::command]
pub async fn musik_direkt(suche: String) -> Result<OeffnenAntwort, String> {
    let Some(p) = DESKTOP.get().cloned() else {
        return Ok(OeffnenAntwort { ok: false, name: suche, text: "Bedienung noch nicht bereit.".into(), sagen: String::new(), geprueft: false });
    };
    let s = suche.clone();
    let ab = std::time::Instant::now();
    let r = tauri::async_runtime::spawn_blocking(move || p.musik_bericht(&s)).await.map_err(|e| e.to_string())?;
    Ok(match r {
        Ok(b) => {
            protokoll(if b.ok { "werkzeug" } else { "blockiert" }, &format!("Spotify „{suche}“ nach {:.1} s: {}", ab.elapsed().as_secs_f32(), b.sagen));
            OeffnenAntwort { ok: b.ok, name: suche, text: b.text, sagen: b.sagen, geprueft: b.geprueft }
        }
        Err(e) => OeffnenAntwort { ok: false, name: suche, text: e.to_string(), sagen: String::new(), geprueft: false },
    })
}

/// Was läuft gerade wirklich? (für „was läuft?“ ohne KI-Runde)
#[tauri::command]
pub async fn musik_laeuft() -> Result<String, String> {
    let stand = tauri::async_runtime::spawn_blocking(crate::medien::laeuft).await.map_err(|e| e.to_string())?;
    Ok(nova_core::medien::stand_text(&stand))
}
