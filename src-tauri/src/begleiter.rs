//! Nova als kleiner Begleiter: statt eines Fensters sitzt ein runder Kopf mit zwei Augen unten links auf dem
//! Bildschirm (verschiebbar). Redet, hört oder denkt Nova, geht daneben eine Sprechblase auf. Einstellungen,
//! Karten, Gehirn & Co. lassen das Fenster kurz wachsen und danach wieder zum Kopf zusammenschrumpfen.
//!
//! Das Fenster ist durchsichtig und so klein wie nötig, damit es keine Klicks auf dem Desktop schluckt.
//! Der Anker ist die linke untere Ecke: dort bleibt der Kopf, egal wie groß das Fenster gerade ist.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{Manager, State};

use crate::{desktop, AppState, CmdResult};

/// Wie groß das Fenster gerade ist (logische Pixel)
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Modus {
    /// nur der Kopf
    Klein,
    /// Kopf + Sprechblase / Menü beim Drüberfahren
    Blase,
    /// Einstellungen oder Karten neben dem Kopf
    Panel,
    /// Gehirn, Welt-Netz, Bühne: frei auf dem ganzen Hauptbildschirm (durchsichtig, ohne Fensterrahmen)
    Gross,
}

impl Modus {
    pub fn von(name: &str) -> Modus {
        match name {
            "blase" => Modus::Blase,
            "panel" => Modus::Panel,
            "gross" => Modus::Gross,
            _ => Modus::Klein,
        }
    }
    /// Fenstergröße (logisch)
    pub fn groesse(self) -> (f64, f64) {
        match self {
            Modus::Klein => (KOPF, KOPF),
            Modus::Blase => (420.0, 250.0),
            Modus::Panel => (460.0, 720.0),
            Modus::Gross => (1180.0, 760.0),
        }
    }
}

/// Kantenlänge des Fensters, wenn nur der Kopf zu sehen ist (Kopf 76 px + Rand für den Schein)
pub const KOPF: f64 = 104.0;
/// Höhe der Windows-Taskleiste (logisch), die der große Modus frei lässt
pub const TASKLEISTE: f64 = 48.0;

struct Zustand {
    modus: Modus,
    /// linke untere Ecke (physische Pixel)
    anker: Option<(i32, i32)>,
    /// zuletzt verschoben (zum Speichern mit kurzer Verzögerung)
    geaendert: Option<Instant>,
    /// wir setzen die Position gerade selbst: dieses Verschieben nicht als „er hat ihn gezogen“ werten
    selbst_bis: Option<Instant>,
}

static ZUSTAND: Mutex<Zustand> = Mutex::new(Zustand { modus: Modus::Klein, anker: None, geaendert: None, selbst_bis: None });
static AKTIV: AtomicBool = AtomicBool::new(false);

fn zustand() -> std::sync::MutexGuard<'static, Zustand> {
    ZUSTAND.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn aktiv() -> bool {
    AKTIV.load(Ordering::Relaxed)
}

/// Bildschirm, auf dem ein Punkt liegt (sonst der Hauptbildschirm)
fn bildschirm_bei(mons: &[desktop::MonitorInfo], p: (i32, i32)) -> Option<desktop::MonitorInfo> {
    mons.iter()
        .find(|m| p.0 >= m.x && p.0 < m.x + m.width as i32 && p.1 > m.y && p.1 <= m.y + m.height as i32)
        .or_else(|| mons.iter().find(|m| m.primary))
        .or_else(|| mons.first())
        .cloned()
}

/// Reine Rechnung (testbar): wo das Fenster für einen Modus hinkommt. Gibt (x, y, breite, höhe) in physischen Pixeln.
pub fn platz(modus: Modus, anker: (i32, i32), m: &desktop::MonitorInfo, scale: f64) -> (i32, i32, i32, i32) {
    let (lw, lh) = modus.groesse();
    let w = ((lw * scale) as i32).min(m.width as i32);
    let h = ((lh * scale) as i32).min(m.height as i32);
    let (mx, my, mw, mh) = (m.x, m.y, m.width as i32, m.height as i32);
    if modus == Modus::Gross {
        // Der ganze Bildschirm, nur die Taskleiste unten bleibt frei: Die Kugel schwebt direkt auf dem Desktop
        let leiste = ((TASKLEISTE * scale) as i32).min(mh / 4);
        return (mx, my, mw, mh - leiste);
    }
    // Kopf bleibt, wo er ist: linke untere Ecke = Anker. Ist rechts oder oben kein Platz, rückt das Fenster in den Bildschirm.
    let x = anker.0.clamp(mx, (mx + mw - w).max(mx));
    let y = (anker.1 - h).clamp(my, (my + mh - h).max(my));
    (x, y, w, h)
}

/// Standardplatz: unten links auf dem Hauptbildschirm, über der Taskleiste
fn standard_anker(mons: &[desktop::MonitorInfo], scale: f64) -> Option<(i32, i32)> {
    let m = mons.iter().find(|m| m.primary).or_else(|| mons.first())?;
    let rand = (14.0 * scale) as i32;
    let leiste = (56.0 * scale) as i32;
    Some((m.x + rand, m.y + m.height as i32 - leiste))
}

/// Fenster für den Begleiter herrichten (beim Start und wenn er den Begleiter einschaltet)
pub fn einrichten(app: &tauri::AppHandle, gespeichert: Option<(i32, i32)>) {
    let Some(main) = app.get_webview_window("main") else { return };
    AKTIV.store(true, Ordering::Relaxed);
    let scale = main.scale_factor().unwrap_or(1.0);
    let mons = desktop::monitors();
    // gespeicherte Stelle nur nehmen, wenn sie noch auf einem Bildschirm liegt (Bildschirm abgesteckt?)
    let anker = gespeichert
        .filter(|p| mons.iter().any(|m| p.0 >= m.x && p.0 < m.x + m.width as i32 && p.1 > m.y && p.1 <= m.y + m.height as i32))
        .or_else(|| standard_anker(&mons, scale));
    {
        let mut z = zustand();
        z.anker = anker;
        z.modus = Modus::Klein;
    }
    let _ = main.set_decorations(false);
    let _ = main.set_shadow(false);
    let _ = main.set_always_on_top(true);
    let _ = main.set_skip_taskbar(true);
    let _ = main.set_resizable(false);
    let _ = main.set_min_size(None::<tauri::LogicalSize<f64>>);
    setzen(app, Modus::Klein);
    let _ = main.show();
}

/// Zurück zum normalen Fenster (wenn er den Begleiter ausschaltet)
pub fn ausschalten(app: &tauri::AppHandle) {
    AKTIV.store(false, Ordering::Relaxed);
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_skip_taskbar(false);
        let _ = main.set_resizable(true);
        let _ = main.set_shadow(true);
    }
}

/// Fenstergröße für einen Modus setzen, Kopf bleibt an seinem Platz
fn setzen(app: &tauri::AppHandle, modus: Modus) {
    let Some(main) = app.get_webview_window("main") else { return };
    let scale = main.scale_factor().unwrap_or(1.0);
    let mons = desktop::monitors();
    let anker = {
        let mut z = zustand();
        z.modus = modus;
        z.selbst_bis = Some(Instant::now() + Duration::from_millis(400));
        z.anker.or_else(|| standard_anker(&mons, scale))
    };
    let Some(anker) = anker else { return };
    // Groß immer auf dem Hauptbildschirm, sonst dort, wo der Kopf sitzt
    let m = if modus == Modus::Gross {
        mons.iter().find(|m| m.primary).or_else(|| mons.first()).cloned()
    } else {
        bildschirm_bei(&mons, (anker.0, anker.1 - 1))
    };
    let Some(m) = m else { return };
    let (x, y, w, h) = platz(modus, anker, &m, scale);
    // erst schrumpfen/wachsen, dann an die Stelle (sonst springt der Kopf kurz)
    let _ = main.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
    let _ = main.set_position(tauri::PhysicalPosition::new(x, y));
}

/// Das Fenster wurde verschoben. Hat er den Kopf gezogen, merken wir uns die neue Stelle.
pub fn verschoben(app: &tauri::AppHandle, pos: tauri::PhysicalPosition<i32>) {
    if !aktiv() {
        return;
    }
    let Some(main) = app.get_webview_window("main") else { return };
    let Ok(size) = main.outer_size() else { return };
    let mut z = zustand();
    if z.selbst_bis.is_some_and(|t| Instant::now() < t) {
        return;
    }
    if !matches!(z.modus, Modus::Klein | Modus::Blase) {
        return;
    }
    z.anker = Some((pos.x, pos.y + size.height as i32));
    z.geaendert = Some(Instant::now());
}

/// Neue Stelle kurz nach dem Ziehen in den Einstellungen sichern (nicht bei jedem Pixel)
pub fn merken_schleife(app: tauri::AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1500));
        let anker = {
            let mut z = zustand();
            match z.geaendert {
                Some(t) if t.elapsed() > Duration::from_millis(1200) => {
                    z.geaendert = None;
                    z.anker
                }
                _ => None,
            }
        };
        let Some(anker) = anker else { continue };
        let state = app.state::<AppState>();
        let mut s = state.settings();
        if s.begleiter_pos == Some(anker) {
            continue;
        }
        s.begleiter_pos = Some(anker);
        if s.save(&state.settings_path).is_ok() {
            *state.settings.write().unwrap_or_else(|e| e.into_inner()) = s;
        }
    });
}

/// Die Oberfläche sagt, wie viel Platz sie gerade braucht: klein / blase / panel / gross
#[tauri::command]
pub fn begleiter_modus(app: tauri::AppHandle, modus: String) -> CmdResult<()> {
    if !aktiv() {
        return Ok(());
    }
    let neu = Modus::von(&modus);
    if zustand().modus == neu {
        return Ok(());
    }
    let a = app.clone();
    let _ = app.run_on_main_thread(move || setzen(&a, neu));
    Ok(())
}

/// Maus auf dem Kopf gedrückt: Fenster mit der Maus mitziehen
#[tauri::command]
pub fn begleiter_ziehen(app: tauri::AppHandle) -> CmdResult<()> {
    if let Some(main) = app.get_webview_window("main") {
        main.start_dragging().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Begleiter an/aus (Knopf in der Oberfläche)
#[tauri::command]
pub fn begleiter_schalten(app: tauri::AppHandle, state: State<'_, AppState>, an: bool) -> CmdResult<bool> {
    let mut s = state.settings();
    s.begleiter = an;
    s.save(&state.settings_path).map_err(|e| e.to_string())?;
    *state.settings.write().unwrap_or_else(|e| e.into_inner()) = s;
    let a = app.clone();
    let _ = app.run_on_main_thread(move || crate::place_home(&a));
    Ok(an)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(x: i32, y: i32, w: u32, h: u32) -> desktop::MonitorInfo {
        desktop::MonitorInfo { x, y, width: w, height: h, primary: true }
    }

    #[test]
    fn kopf_bleibt_an_seinem_platz() {
        let m = mon(0, 0, 1920, 1080);
        let anker = (14, 1024);
        let (x, y, w, h) = platz(Modus::Klein, anker, &m, 1.0);
        assert_eq!((x, y + h), anker);
        assert_eq!((w, h), (104, 104));
        // Blase wächst nach oben und rechts, die linke untere Ecke bleibt
        let (x2, y2, _, h2) = platz(Modus::Blase, anker, &m, 1.0);
        assert_eq!((x2, y2 + h2), anker);
    }

    #[test]
    fn panel_bleibt_im_bildschirm() {
        let m = mon(0, 0, 1920, 1080);
        // ganz rechts oben hingeschoben: das Panel rückt nach links/unten in den Bildschirm
        let (x, y, w, h) = platz(Modus::Panel, (1900, 200), &m, 1.0);
        assert!(x + w <= 1920 && y >= 0 && y + h <= 1080);
    }

    #[test]
    fn gross_fuellt_den_bildschirm_ausser_taskleiste() {
        let m = mon(1920, 0, 2560, 1440);
        let (x, y, w, h) = platz(Modus::Gross, (1940, 1400), &m, 1.5);
        assert_eq!((x, y, w), (1920, 0, 2560));
        assert_eq!(h, 1440 - 72);
    }

    #[test]
    fn modus_namen() {
        assert_eq!(Modus::von("panel"), Modus::Panel);
        assert_eq!(Modus::von("quatsch"), Modus::Klein);
    }
}
