//! Die Augen für Novas Nachprüfung (nova_core::nachpruefen): offene Fenster lesen, und eine späte Meldung, wenn
//! sich nach einem „startet gerade“ herausstellt, dass es doch nicht aufging.

use nova_core::nachpruefen::{Augen, Fenster};
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter};

static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn starten(app: &AppHandle) {
    let _ = APP.set(app.clone());
    nova_core::nachpruefen::augen_setzen(std::sync::Arc::new(PcAugen));
}

/// Offene Fenster über Windows (ohne Novas eigene Fenster).
pub struct PcAugen;

impl Augen for PcAugen {
    fn fenster(&self) -> Option<Vec<Fenster>> {
        if !cfg!(windows) {
            return None;
        }
        let mons = crate::desktop::monitors();
        Some(
            crate::desktop::imp::windows(&mons)
                .into_iter()
                .filter(|w| !w.app.to_lowercase().starts_with("nova"))
                .map(|w| Fenster { id: w.id, app: w.app, titel: w.title, vorne: w.foreground && !w.minimized })
                .collect(),
        )
    }
}

/// Nova sagt später von selbst, was die Nachprüfung noch herausgefunden hat (Hinweis-Karte + Stimme).
pub fn nachmelden(text: &str) {
    crate::schnell::protokoll("info", &format!("Nachprüfung: {text}"));
    if let Some(app) = APP.get() {
        let _ = app.emit("nova-notice", nova_core::scheduler::Notice { kind: "nachpruefung".into(), text: text.to_string() });
    }
}

/// Die Oberfläche meldet, ob eine Karte wirklich zu sehen ist (oder ging nicht).
#[tauri::command]
pub fn karte_quittung(id: String, fehler: Option<String>) {
    nova_core::tools::display::quittieren(&id, fehler.filter(|f| !f.trim().is_empty()));
}
