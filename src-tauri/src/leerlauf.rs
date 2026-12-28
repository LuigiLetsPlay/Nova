//! Leerlauf: wie lange er schon nichts mehr am PC gemacht hat, und dann die Hintergrund-Aufträge abarbeiten.
//!
//! Alle 5 Sekunden wird geprüft, wann die letzte Maus- oder Tastatureingabe war. Ist er lange genug weg
//! (Einstellung `leerlauf_minuten`), arbeitet Nova den nächsten Auftrag ab – ohne zu sprechen. Kommt er zurück,
//! bricht Nova sofort ab und macht beim nächsten Leerlauf weiter. Was erledigt wurde, erfährt er, sobald er wieder
//! da ist.
//!
//! Wichtig: Bedient Nova selbst Maus und Tastatur, zählt Windows das auch als „Eingabe“. Darum merkt sich Nova,
//! wann er selbst getippt/geklickt hat ([`eigene_eingabe`]), und rechnet das heraus.

use crate::AppState;
use nova_core::handy::Device;
use nova_core::scheduler::Notice;
use nova_core::tools::auftraege;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{Emitter, Manager};

/// Tick (ms seit Windows-Start) der letzten eigenen Eingabe von Nova, 0 = nie.
static EIGEN_VON: AtomicU32 = AtomicU32::new(0);
static EIGEN_BIS: AtomicU32 = AtomicU32::new(0);
/// Tick seiner letzten echten Eingabe (0 = noch keine gesehen).
static SEINE_LETZTE: AtomicU32 = AtomicU32::new(0);
/// So lange nach einer eigenen Aktion gilt eine Eingabe noch als Novas eigene (Windows meldet leicht verzögert).
const NACHLAUF_MS: u32 = 400;

/// Gehört eine Eingabe zum Tick `t` zu Novas eigener Aktion zwischen `von` und `bis`? (Tick-Zähler läuft über.)
fn ist_eigen(t: u32, von: u32, bis: u32) -> bool {
    von != 0 && t.wrapping_sub(von) <= bis.wrapping_sub(von).wrapping_add(NACHLAUF_MS)
}

/// Rechnet aus der letzten Eingabe laut Windows seine echte Leerlaufzeit in Sekunden.
fn leerlauf_aus(jetzt: u32, letzte_eingabe: u32) -> u64 {
    let (von, bis) = (EIGEN_VON.load(Ordering::SeqCst), EIGEN_BIS.load(Ordering::SeqCst));
    if !ist_eigen(letzte_eingabe, von, bis) || SEINE_LETZTE.load(Ordering::SeqCst) == 0 {
        SEINE_LETZTE.store(letzte_eingabe.max(1), Ordering::SeqCst);
    }
    (jetzt.wrapping_sub(SEINE_LETZTE.load(Ordering::SeqCst)) / 1000) as u64
}

#[cfg(windows)]
fn tick() -> u32 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}

#[cfg(not(windows))]
fn tick() -> u32 {
    0
}

/// Nova bedient gleich selbst Maus/Tastatur (`anfang = true`) bzw. ist damit fertig.
pub fn eigene_eingabe(anfang: bool) {
    let t = tick().max(1);
    if anfang {
        EIGEN_VON.store(t, Ordering::SeqCst);
    }
    EIGEN_BIS.store(t, Ordering::SeqCst);
}

#[cfg(windows)]
pub fn sekunden_ohne_eingabe() -> Option<u64> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if unsafe { GetLastInputInfo(&mut info) } == 0 {
        return None;
    }
    Some(leerlauf_aus(tick(), info.dwTime))
}

#[cfg(not(windows))]
pub fn sekunden_ohne_eingabe() -> Option<u64> {
    None
}

/// Startet den Wächter. Läuft, solange Nova läuft.
pub fn starte(app: tauri::AppHandle) {
    auftraege::setze_leerlauf_messung(sekunden_ohne_eingabe);
    tauri::async_runtime::spawn(async move {
        let laeuft = Arc::new(AtomicBool::new(false));
        // Hat Nova den laufenden Auftrag abgebrochen, weil er zurückkam?
        let abgebrochen = Arc::new(AtomicBool::new(false));
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let state = app.state::<AppState>();
            let s = state.settings();
            let Some(idle) = auftraege::leerlauf_sekunden() else { continue };
            let schwelle = s.leerlauf_minuten.max(0) as u64 * 60;
            let weg = schwelle > 0 && idle >= schwelle;
            if !weg {
                if laeuft.load(Ordering::SeqCst) {
                    // Er ist wieder da: sofort aufhören, Maus und Tastatur gehören ihm
                    if !abgebrochen.swap(true, Ordering::SeqCst) {
                        state.brain.stop();
                    }
                } else if idle < 90 && !state.busy.load(Ordering::Relaxed) {
                    // Er ist da und Nova ist frei: erzählen, was erledigt wurde
                    if let Some(text) = auftraege::bericht(&auftraege::neuigkeiten(&state.memory)) {
                        if state.handy.device() == Device::Handy {
                            let _ = state.handy.send(&text).await;
                        } else {
                            let _ = app.emit("nova-notice", Notice { kind: "auftrag".into(), text });
                        }
                    }
                }
                continue;
            }
            if laeuft.load(Ordering::SeqCst) || state.busy.load(Ordering::Relaxed) {
                continue;
            }
            let Some(a) = auftraege::naechster(&state.memory) else { continue };
            laeuft.store(true, Ordering::SeqCst);
            abgebrochen.store(false, Ordering::SeqCst);
            let (app2, laeuft2, abgebrochen2) = (app.clone(), laeuft.clone(), abgebrochen.clone());
            let anweisung = auftraege::anweisung(&a, &s.user_name, idle / 60);
            tauri::async_runtime::spawn(async move {
                let state = app2.state::<AppState>();
                let (antwort, ok) = state.brain.hintergrund_auftrag(&anweisung).await;
                let (fertig, ergebnis) = auftraege::auswerten(&antwort);
                let unterbrochen = abgebrochen2.load(Ordering::SeqCst);
                auftraege::eintragen(&state.memory, a.id, ok && fertig && !unterbrochen, unterbrochen, &ergebnis);
                laeuft2.store(false, Ordering::SeqCst);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eigene_eingaben_zaehlen_nicht_als_seine() {
        // Er tippt bei Tick 10_000, danach nichts mehr
        assert_eq!(leerlauf_aus(70_000, 10_000), 60);
        // Nova klickt zwischen 100_000 und 100_200: Windows meldet 100_150 als letzte Eingabe
        EIGEN_VON.store(100_000, Ordering::SeqCst);
        EIGEN_BIS.store(100_200, Ordering::SeqCst);
        assert_eq!(leerlauf_aus(101_000, 100_150), 91);
        // Knapp danach (Nachlauf) auch noch Novas eigene
        assert_eq!(leerlauf_aus(101_000, 100_500), 91);
        // Er bewegt die Maus bei 105_000: das ist er
        assert_eq!(leerlauf_aus(106_000, 105_000), 1);
        assert!(!ist_eigen(99_999, 100_000, 100_200));
    }
}
