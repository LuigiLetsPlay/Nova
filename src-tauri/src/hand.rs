//! Novas „Hände“ am PC: Das Live-Gespräch klickt, tippt und öffnet direkt (siehe `nova_core::hand`).
//!
//! Ablauf pro Schritt: prüfen (gestoppt? gesperrt? hat er selbst zur Maus gegriffen?), ausführen, kurz warten,
//! Bildschirm fotografieren, Bild + kurzer Text zurück an das Live-Modell. Keine zweite KI dazwischen.
//!
//! Sicherungen, die immer gelten:
//! - Esc oder der Stopp-Knopf in der Leiste halten alles an, bis er wieder etwas sagt.
//! - Bewegt er selbst die Maus, lässt Nova sofort los.
//! - Die Spiel-Sperre aus `hintergrund` gilt hier NICHT: Diese Schritte kommen direkt aus seinem gesprochenen Befehl.
//!   (Sie bleibt für alles, was Nova von sich aus oder im Hintergrund tut.)
//! - Höchstens `MAX_SCHRITTE` Schritte pro Wunsch; gespeicherte Schlüssel werden nie getippt.
//! - Solange Nova steuert, lassen sich Novas eigene Freigaben nicht anklicken (`control_active`).

use crate::computer::Control;
use crate::{desktop, AppState};
use nova_core::computer::{ComputerDriver, ComputerOutput};
use nova_core::hand::{self, Budget, Schritt};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

/// Nova hat vor und nach dem Zeichnen ein Foto verglichen: An der Stelle hat sich nichts geändert.
const LEERES_BLATT: &str = "Die Maus ist die Striche gefahren, aber auf dem Bildschirm hat sich dort NICHTS verändert – es ist nichts gezeichnet.     Sag ihm das ehrlich und behaupte nicht, es sei etwas zu sehen. Mögliche Gründe: Die Stelle liegt nicht in der Zeichenfläche,     es ist kein Stift oder Pinsel gewählt, oder das Malprogramm ist nicht vorne. Schau mit pc_schauen genau hin und versuch es anders.";

/// Ohne neuen Schritt endet die Steuerung nach dieser Zeit von selbst (Leiste weg).
const RUHE: Duration = Duration::from_secs(12);
/// So weit darf der Mauszeiger von der Stelle abweichen, an der Nova ihn gelassen hat (in Bild-Punkten).
const MAUS_SPIEL: i64 = 14;

pub struct Hand {
    pub control: Arc<Control>,
    start: Instant,
    /// Eine Steuer-Runde läuft (Leiste sichtbar)
    sitzung: AtomicBool,
    /// Zeitpunkt des letzten Schritts (ms seit `start`)
    zuletzt: AtomicU64,
    /// Er hat selbst zur Maus gegriffen oder gestoppt: nichts mehr anfassen, bis er wieder etwas sagt
    losgelassen: AtomicBool,
    budget: Mutex<Budget>,
    /// Wo Nova den Mauszeiger zuletzt gelassen hat
    maus: Mutex<Option<(i64, i64)>>,
    /// Zählt die Markierungen (die neueste bestimmt, wann das Zeige-Fenster wieder verschwindet)
    zeiger_nr: AtomicU64,
}

fn sperre<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// „X=12, Y=34“ aus dem Treiber lesen.
pub fn zeiger_lesen(text: &str) -> Option<(i64, i64)> {
    let zahl = |teil: &str| teil.split('=').nth(1)?.trim().parse::<i64>().ok();
    let mut teile = text.split(',');
    Some((zahl(teile.next()?)?, zahl(teile.next()?)?))
}

/// „1024x576“ aus dem Treiber lesen.
pub fn groesse_lesen(text: &str) -> Option<(u32, u32)> {
    let (b, h) = text.trim().split_once('x')?;
    Some((b.parse().ok()?, h.parse().ok()?))
}

/// Hat er die Maus selbst bewegt, seit Nova sie zuletzt abgelegt hat?
pub fn selbst_bewegt(gelassen: Option<(i64, i64)>, jetzt: Option<(i64, i64)>) -> bool {
    match (gelassen, jetzt) {
        (Some((ax, ay)), Some((bx, by))) => (ax - bx).abs() > MAUS_SPIEL || (ay - by).abs() > MAUS_SPIEL,
        _ => false,
    }
}

impl Hand {
    pub fn new(control: Arc<Control>) -> Arc<Self> {
        Arc::new(Self {
            control,
            start: Instant::now(),
            sitzung: AtomicBool::new(false),
            zuletzt: AtomicU64::new(0),
            losgelassen: AtomicBool::new(false),
            budget: Mutex::new(Budget::default()),
            maus: Mutex::new(None),
            zeiger_nr: AtomicU64::new(0),
        })
    }

    fn jetzt(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// Er hat einen neuen Wunsch gesagt: Zähler zurück, Stopp und „losgelassen“ aufheben.
    pub fn neu(&self, gehirn_arbeitet: bool) {
        sperre(&self.budget).neu();
        *sperre(&self.maus) = None;
        self.losgelassen.store(false, Ordering::SeqCst);
        // Die Stopp-Flagge teilt sich die Hand mit dem Gehirn: nur aufheben, wenn dort gerade nichts läuft
        if !gehirn_arbeitet {
            self.control.stop.store(false, Ordering::SeqCst);
        }
    }

    fn zeiger(&self) -> Option<(i64, i64)> {
        match self.control.execute("cursor_position", &json!({})) {
            Ok(ComputerOutput::Text(t)) => zeiger_lesen(&t),
            _ => None,
        }
    }

    fn bild_groesse(&self) -> (u32, u32) {
        match self.control.execute("groesse", &json!({})) {
            Ok(ComputerOutput::Text(t)) => groesse_lesen(&t).unwrap_or((1024, 576)),
            _ => (1024, 576),
        }
    }

    /// Das vordere Fenster (nicht Nova selbst): Titel, Programm, Bildschirm-Nummer.
    fn vorne(&self) -> Option<desktop::WindowInfo> {
        let nova = self.control.nova_window();
        desktop::imp::windows(&desktop::monitors()).into_iter().find(|w| w.foreground && w.id != nova)
    }

    /// Auf welchem Bildschirm arbeitet Nova? Sein Wunsch, sonst der mit dem vorderen Fenster.
    fn bildschirm(&self, wunsch: Option<usize>) {
        let nr = wunsch.or_else(|| self.vorne().map(|w| w.monitor).filter(|m| *m >= 1));
        if let Some(nr) = nr {
            self.control.monitor.store(nr, Ordering::SeqCst);
        }
    }

    /// Markiert eine Stelle (0–1000 im Bild) mit einem Ring auf seinem Bildschirm. Das Fenster dafür ist durchsichtig,
    /// lässt Klicks durch und taucht in Bildschirmfotos nicht auf.
    fn zeigen(self: &Arc<Self>, x: f64, y: f64, text: &str, striche: &[Vec<[f64; 2]>]) {
        use tauri::{Emitter, Manager};
        let mons = desktop::monitors();
        let Some(m) = mons.get(desktop::selected_index(&mons, self.control.monitor.load(Ordering::SeqCst))) else { return };
        let Some(w) = self.control.app.get_webview_window("zeiger") else { return };
        let _ = w.set_position(tauri::PhysicalPosition::new(m.x, m.y));
        let _ = w.set_size(tauri::PhysicalSize::new(m.width, m.height));
        let _ = w.set_ignore_cursor_events(true);
        let _ = w.show();
        let _ = w.emit("zeiger", json!({"x": x, "y": y, "text": text, "striche": striche}));
        let nr = self.zeiger_nr.fetch_add(1, Ordering::SeqCst) + 1;
        let gemalt = !striche.is_empty();
        let ich = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(if gemalt { 20 } else { 8 }));
            if ich.zeiger_nr.load(Ordering::SeqCst) == nr {
                if let Some(w) = ich.control.app.get_webview_window("zeiger") {
                    let _ = w.hide();
                }
            }
        });
    }

    /// Wartet, bis ein anderes Fenster vorne ist als `davor` (z. B. das gerade gestartete Programm). true = ist da.
    fn warte_auf_fenster(&self, davor: Option<isize>, hoechstens_ms: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(hoechstens_ms) {
            std::thread::sleep(Duration::from_millis(70));
            if self.control.stop.load(Ordering::SeqCst) {
                return false;
            }
            let jetzt = self.vorne().map(|w| w.id);
            if jetzt.is_some() && jetzt != davor {
                // dem Fenster einen Moment zum Aufbauen geben
                std::thread::sleep(Duration::from_millis(350));
                return true;
            }
        }
        false
    }

    fn beginnen(self: &Arc<Self>) -> Result<(), String> {
        self.zuletzt.store(self.jetzt(), Ordering::SeqCst);
        if self.sitzung.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        if self.control.active.load(Ordering::SeqCst) {
            self.sitzung.store(false, Ordering::SeqCst);
            return Err("Nova arbeitet gerade schon mit Maus und Tastatur an einem anderen Auftrag. Warte, bis der fertig ist.".into());
        }
        self.control.leicht_beginnen();
        let ich = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(400));
            let still = ich.jetzt().saturating_sub(ich.zuletzt.load(Ordering::SeqCst)) > RUHE.as_millis() as u64;
            if still || ich.control.stop.load(Ordering::SeqCst) || !ich.sitzung.load(Ordering::SeqCst) {
                ich.beenden();
                break;
            }
        });
        Ok(())
    }

    fn beenden(&self) {
        if self.sitzung.swap(false, Ordering::SeqCst) {
            self.control.leicht_beenden();
        }
    }

    /// Ein Schritt. Gibt `{text, bild, breite, hoehe}` zurück (bild = JPEG base64 oder leer).
    pub fn schritt(self: &Arc<Self>, name: &str, args: &Value, apps: &std::collections::BTreeMap<String, String>, geheim: &[String]) -> Result<Value, String> {
        if nova_core::wache::wache().is_lockdown() {
            return Err("Nova ist gerade gesperrt (Sicherheit). Erst entsperren.".into());
        }
        if self.control.stop.load(Ordering::SeqCst) {
            self.losgelassen.store(true, Ordering::SeqCst);
        }
        // Erst der richtige Bildschirm, dann die Bildgröße dazu: Darauf beziehen sich die Klick-Koordinaten
        let vorher = self.control.monitor.load(Ordering::SeqCst);
        if name == "pc_schauen" {
            self.bildschirm(args.get("bildschirm").and_then(Value::as_u64).map(|n| n as usize).filter(|n| (1..=8).contains(n)));
        } else if !self.sitzung.load(Ordering::SeqCst) {
            self.bildschirm(None);
        }
        let bildschirm_gewechselt = vorher != self.control.monitor.load(Ordering::SeqCst);
        let (b, h) = self.bild_groesse();
        let schritt = hand::plan(name, args, b, h, geheim)?;
        let greift = schritt.greift_ein();
        if greift && self.losgelassen.load(Ordering::SeqCst) {
            return Err("Gestoppt: Er hat Stopp gedrückt oder selbst zur Maus gegriffen. Fass nichts mehr an, sag ihm in einem kurzen Satz, dass du aufgehört hast, und warte, bis er wieder etwas sagt.".into());
        }
        if greift && selbst_bewegt(*sperre(&self.maus), self.zeiger()) {
            self.losgelassen.store(true, Ordering::SeqCst);
            *sperre(&self.maus) = None;
            self.beenden();
            return Err("Er bewegt die Maus gerade selbst, also lässt du sofort los. Fass nichts mehr an, sag ihm kurz, dass du aufgehört hast, und warte auf ihn.".into());
        }
        sperre(&self.budget).mehrere(greift, schritt.anzahl())?;
        if greift {
            self.beginnen()?;
        }
        let schirme = desktop::schirme();
        let hier = desktop::selected_index(&desktop::monitors(), self.control.monitor.load(Ordering::SeqCst)) + 1;
        let mut elemente = None;
        let ergebnis = match &schritt {
            // Läuft das Programm schon, kommt DIESES Fenster nach vorne (kein zweites Paint auf einem anderen Bildschirm,
            // in dem Nova dann zeichnet, während er auf das erste schaut)
            Schritt::Oeffnen(n) if desktop::schon_offen(n, self.control.nova_window()).is_some() => {
                let w = desktop::schon_offen(n, self.control.nova_window()).ok_or("Das Fenster ist gerade zugegangen.")?;
                desktop::imp::activate(w.id).map_err(|e| e.to_string())?;
                std::thread::sleep(Duration::from_millis(250));
                format!("{} war schon offen und ist jetzt vorne (Bildschirm {}).", w.app, w.monitor)
            }
            Schritt::Oeffnen(n) => {
                let davor = self.vorne().map(|w| w.id);
                let name = crate::schnell::oeffnen(apps, n)?;
                // Nicht blind warten: weiter, sobald das neue Fenster vorne ist (höchstens 3 Sekunden)
                if self.warte_auf_fenster(davor, 3000) {
                    format!("{name} ist offen.")
                } else if let Ok(w) = desktop::fenster_suchen(n, self.control.nova_window()) {
                    // Lief schon und kam nicht von selbst nach vorne: Fenster holen
                    let _ = desktop::imp::activate(w.id);
                    std::thread::sleep(Duration::from_millis(200));
                    format!("{name} war schon offen und ist jetzt vorne.")
                } else {
                    format!("{name} wurde gestartet, ist aber noch nicht vorne zu sehen (lädt vielleicht noch: schau nochmal).")
                }
            }
            Schritt::Url(u) => {
                let davor = self.vorne().map(|w| (w.id, w.title));
                open::that_detached(u).map_err(|e| format!("Konnte die Seite nicht öffnen: {e}"))?;
                // Der Browser ist oft schon vorne: Dann ändert sich nur der Titel
                let start = Instant::now();
                while start.elapsed() < Duration::from_millis(2500) {
                    std::thread::sleep(Duration::from_millis(80));
                    if self.vorne().map(|w| (w.id, w.title)) != davor && start.elapsed() > Duration::from_millis(250) {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(350));
                "Die Seite geht im Browser auf.".to_string()
            }
            Schritt::Schauen { elemente: mit, .. } => {
                if *mit {
                    if let Some(w) = self.vorne() {
                        elemente = Some(crate::hintergrund::elemente_von(&w.title).unwrap_or_else(|e| format!("(Elemente nicht lesbar: {e})")));
                    }
                }
                format!("Hier ist Bildschirm {hier}. {}", hand::bildschirme_text(&schirme))
            }
            Schritt::Zeigen { x, y, text, striche } => {
                self.zeigen(*x, *y, text, striche);
                if striche.is_empty() {
                    "Die Stelle ist auf seinem Bildschirm markiert (Ring). Du hast nichts angeklickt.".to_string()
                } else {
                    "Das ist jetzt über seinen Bildschirm gemalt (nur eine Einblendung, die nach 20 Sekunden verschwindet: nichts wurde angeklickt und in keinem Programm steht etwas).".to_string()
                }
            }
            Schritt::Fenster { fenster, aktion, bildschirm, bereich } => {
                let (satz, nr) = desktop::fenster_tun(fenster, aktion, bildschirm, bereich, self.control.nova_window())?;
                if nr >= 1 && *aktion != "minimieren" && *aktion != "schliessen" {
                    self.control.monitor.store(nr, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(150));
                satz
            }
            Schritt::Folge(liste) => {
                let mut fertig = 0;
                let mut fehler = None;
                for (i, s) in liste.iter().enumerate() {
                    let Schritt::Treiber { aktion, input } = s else { continue };
                    // Zwischen den Schritten: Hat er gestoppt oder selbst zur Maus gegriffen?
                    if self.control.stop.load(Ordering::SeqCst) {
                        self.losgelassen.store(true, Ordering::SeqCst);
                        fehler = Some("Er hat gestoppt.".to_string());
                        break;
                    }
                    if i > 0 && selbst_bewegt(*sperre(&self.maus), self.zeiger()) {
                        self.losgelassen.store(true, Ordering::SeqCst);
                        fehler = Some("Er hat selbst zur Maus gegriffen, also hast du losgelassen.".to_string());
                        break;
                    }
                    match self.control.execute(aktion, input) {
                        Err(e) => {
                            fehler = Some(e);
                            break;
                        }
                        Ok(ComputerOutput::Text(t)) if t == "NICHTS_ZU_SEHEN" => {
                            fehler = Some(LEERES_BLATT.to_string());
                            break;
                        }
                        Ok(_) => {}
                    }
                    fertig += 1;
                    *sperre(&self.maus) = self.zeiger();
                    self.zuletzt.store(self.jetzt(), Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(if *aktion == "type" || *aktion == "key" { 90 } else { 140 }));
                }
                match fehler {
                    None => format!("Alle {fertig} Schritte sind ausgeführt. Prüf im Bild, ob es so aussieht wie gewollt."),
                    Some(e) => format!("NICHT FERTIG: Nur {fertig} von {} Schritten sind ausgeführt. Grund: {e}", liste.len()),
                }
            }
            Schritt::Element { element, text } => {
                let w = self.vorne().ok_or("Vorne ist gerade kein Fenster, in dem ich etwas drücken könnte.")?;
                crate::leerlauf::eigene_eingabe(true);
                let r = crate::hintergrund::bedienen(&w.title, element, if text.is_some() { "text" } else { "klicken" }, text.as_deref().unwrap_or(""));
                crate::leerlauf::eigene_eingabe(false);
                std::thread::sleep(Duration::from_millis(200));
                r?
            }
            Schritt::Treiber { aktion, input } => {
                let aus = self.control.execute(aktion, input)?;
                // Der Oberfläche einen Moment geben (Menü klappt auf, Seite reagiert), bevor das Foto entsteht
                std::thread::sleep(Duration::from_millis(if *aktion == "type" { 120 } else { 200 }));
                match *aktion {
                    "draw" if matches!(&aus, ComputerOutput::Text(t) if t == "NICHTS_ZU_SEHEN") => format!("NICHT FERTIG: {LEERES_BLATT}"),
                    "draw" => "Gezeichnet, und Nova hat nachgemessen: An der Stelle sind jetzt neue Striche auf dem Bildschirm. Schau im Bild, ob es so aussieht wie gewollt.".to_string(),
                    "wait" => "Gewartet.".to_string(),
                    _ => "Ausgeführt. Prüf im Bild, ob es gewirkt hat.".to_string(),
                }
            }
        };
        // Nach dem Öffnen kann das neue Fenster auf einem anderen Bildschirm liegen: dorthin mitgehen
        if matches!(schritt, Schritt::Oeffnen(_) | Schritt::Url(_)) {
            self.bildschirm(None);
        }
        let hier = desktop::selected_index(&desktop::monitors(), self.control.monitor.load(Ordering::SeqCst)) + 1;
        // Zeiger-Stand erst jetzt merken (bezieht sich auf den Bildschirm, auf dem es weitergeht)
        if greift {
            *sperre(&self.maus) = self.zeiger();
            self.zuletzt.store(self.jetzt(), Ordering::SeqCst);
        } else if bildschirm_gewechselt {
            // Anderer Bildschirm = andere Koordinaten: Der alte Stand passt nicht mehr
            *sperre(&self.maus) = None;
        }
        // Welches Fenster ist vorne, und wo liegt es im Bild? (hilft beim Zielen, auch wenn das Bild einmal fehlt)
        let vorne = self
            .vorne()
            .map(|w| {
                let lage = desktop::monitors()
                    .get(hier - 1)
                    .and_then(|m| desktop::im_raster(w.rect, m))
                    .map(|(l, o, r, u)| format!(" – es liegt im Bild bei x {l}–{r}, y {o}–{u}"))
                    .unwrap_or_default();
                format!("{} ({}){lage}", w.title.chars().take(70).collect::<String>(), w.app)
            })
            .unwrap_or_default();
        let (bild, (b, h)) = match self.control.execute("screenshot", &json!({})) {
            Ok(ComputerOutput::Image { data_b64, .. }) => (data_b64, self.bild_groesse()),
            _ => (String::new(), (b, h)),
        };
        let ergebnis = if schirme.len() > 1 && !matches!(schritt, Schritt::Schauen { .. }) { format!("{ergebnis} (Das Bild zeigt Bildschirm {hier}.)") } else { ergebnis };
        Ok(json!({
            "text": hand::rueckmeldung(&ergebnis, &vorne, elemente.as_deref(), !bild.is_empty()),
            "bild": bild,
            "breite": b,
            "hoehe": h,
        }))
    }
}

/// Ein Schritt aus dem Live-Gespräch (pc_oeffnen, pc_klick, pc_tippen …).
#[tauri::command]
pub async fn hand(state: State<'_, AppState>, name: String, args: Value) -> Result<Value, String> {
    let h = state.hand.clone();
    let s = state.settings();
    let (apps, geheim) = (s.apps.clone(), s.secret_values());
    h.control.tempo.store(hand::tempo_stufe(&s.hand_tempo), Ordering::SeqCst);
    let kurz = format!("{name} {}", args.to_string().chars().take(120).collect::<String>());
    let r = tokio::task::spawn_blocking(move || h.schritt(&name, &args, &apps, &geheim)).await.map_err(|e| e.to_string())?;
    match &r {
        Ok(_) => crate::schnell::protokoll("werkzeug", &format!("Hand: {kurz}")),
        Err(e) => crate::schnell::protokoll("blockiert", &format!("Hand: {kurz} → {e}")),
    }
    r
}

/// Ein Fenster ohne Maus bewegen, direkt aus einem gesprochenen Satz („zieh Spotify auf den Hauptbildschirm“).
/// `aktion`: verschieben (Standard), maximieren, minimieren, schliessen, vorne.
#[tauri::command]
pub async fn fenster_setzen(state: State<'_, AppState>, fenster: String, bildschirm: String, aktion: Option<String>) -> Result<String, String> {
    if nova_core::wache::wache().is_lockdown() {
        return Err("Nova ist gerade gesperrt (Sicherheit). Erst entsperren.".into());
    }
    let nova = state.hand.control.nova_window();
    let aktion = aktion.unwrap_or_else(|| "verschieben".into());
    let kurz = format!("{aktion} „{fenster}“ → {bildschirm}");
    let r = tokio::task::spawn_blocking(move || desktop::fenster_tun(&fenster, &aktion, &bildschirm, "", nova).map(|(satz, _)| satz))
        .await
        .map_err(|e| e.to_string())?;
    match &r {
        Ok(t) => crate::schnell::protokoll("werkzeug", &format!("Fenster: {kurz} → {t}")),
        Err(e) => crate::schnell::protokoll("blockiert", &format!("Fenster: {kurz} → {e}")),
    }
    r
}

/// Er hat einen neuen Wunsch gesagt.
#[tauri::command]
pub fn hand_neu(state: State<'_, AppState>) {
    state.hand.neu(state.busy.load(Ordering::SeqCst));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treiber_antworten_lesen() {
        assert_eq!(zeiger_lesen("X=512, Y=288"), Some((512, 288)));
        assert_eq!(zeiger_lesen("X=-3, Y=0"), Some((-3, 0)));
        assert_eq!(zeiger_lesen("OK"), None);
        assert_eq!(groesse_lesen("1024x576"), Some((1024, 576)));
        assert_eq!(groesse_lesen("kaputt"), None);
    }

    #[test]
    fn eigene_mausbewegung_wird_erkannt() {
        assert!(!selbst_bewegt(None, Some((5, 5))), "ohne eigenen letzten Stand kein Alarm");
        assert!(!selbst_bewegt(Some((100, 100)), Some((104, 97))), "kleines Zittern zählt nicht");
        assert!(selbst_bewegt(Some((100, 100)), Some((160, 100))));
        assert!(selbst_bewegt(Some((100, 100)), Some((100, 60))));
        assert!(!selbst_bewegt(Some((100, 100)), None));
    }
}
