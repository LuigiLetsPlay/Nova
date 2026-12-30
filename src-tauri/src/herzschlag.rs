//! Herzschlag (Idee von OpenClaw): Nova schaut alle paar Minuten von selbst in seine Prüfliste
//! `Nova/HERZSCHLAG.md` im Notizbuch und tut, was gerade fällig ist – ohne dass er fragen muss.
//!
//! - Steht nichts in der Liste, passiert nichts (keine KI-Anfrage, kostet nichts).
//! - Nova fasst dabei Maus und Tastatur nicht an, solange er am PC ist (dafür gibt es die Hintergrund-Aufträge).
//! - Hat Nova etwas zu sagen, kommt es als Hinweis (oder aufs Handy, wenn Nova gerade dort lebt).
//! - Nebenbei schreibt Nova das Gedächtnis als Notizen ins Notizbuch (`Gedächtnis/…`).
//!
//! Einstellung `herzschlag_minuten` (Standard 30, 0 = aus).

use crate::AppState;
use chrono::Local;
use nova_core::handy::Device;
use nova_core::scheduler::Notice;
use nova_core::tools::notizbuch;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

/// Standard-Ordner des Notizbuchs: Dokumente\Nova-Notizbuch (sonst im Datenordner).
pub fn standard_ordner(data_dir: &std::path::Path) -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|p| PathBuf::from(p).join("Documents").join("Nova-Notizbuch"))
        .filter(|p| p.parent().is_some_and(|d| d.is_dir()))
        .unwrap_or_else(|| data_dir.join("notizbuch"))
}

fn minuten(state: &AppState) -> u64 {
    let s = state.settings();
    match s.extra.get("herzschlag_minuten") {
        Some(v) => v.as_u64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())).unwrap_or(30),
        None => 30,
    }
}

fn anweisung(name: &str, aufgaben: &[String], zeit: &str) -> String {
    format!(
        "[Herzschlag – du schaust von selbst nach, {name} hat nichts gefragt. Jetzt: {zeit}.]\n\
         Seine Prüfliste (aus Nova/HERZSCHLAG.md im Notizbuch):\n{}\n\n\
         Prüfe Punkt für Punkt, ob JETZT etwas davon fällig ist oder zutrifft, und erledige das mit deinen Werkzeugen. \
         Maus und Tastatur nicht benutzen (er sitzt vielleicht gerade dran). Nichts senden, kaufen oder löschen. \
         Ist nichts fällig oder nichts Neues passiert, antworte NUR mit dem Wort NICHTS. Sonst antworte mit einem \
         kurzen Satz an ihn, was los ist bzw. was du getan hast.",
        aufgaben.iter().map(|a| format!("- {a}")).collect::<Vec<_>>().join("\n")
    )
}

/// Startet den Herzschlag. Läuft, solange Nova läuft.
pub fn starte(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Erst nach dem Start in Ruhe einrichten
        tokio::time::sleep(Duration::from_secs(20)).await;
        let mut letzter = Instant::now();
        let mut gespiegelt: Option<Instant> = None;
        loop {
            let state = app.state::<AppState>();
            let ordner = state.notizbuch_ordner();
            let _ = notizbuch::einrichten(&ordner);
            // Gedächtnis als Notizen höchstens alle 10 Minuten neu schreiben
            if gespiegelt.is_none_or(|t| t.elapsed() > Duration::from_secs(600)) {
                gespiegelt = Some(Instant::now());
                let name = state.settings().user_name;
                if let Ok(fakten) = state.memory.facts() {
                    let _ = notizbuch::gedaechtnis_spiegeln(&ordner, &fakten, &name);
                }
            }
            let takt = minuten(&state);
            if takt > 0 && letzter.elapsed() >= Duration::from_secs(takt * 60) && !state.busy.load(std::sync::atomic::Ordering::Relaxed) {
                letzter = Instant::now();
                let text = std::fs::read_to_string(ordner.join(notizbuch::HERZSCHLAG)).unwrap_or_default();
                let aufgaben = notizbuch::herzschlag_aufgaben(&text);
                if !aufgaben.is_empty() {
                    let s = state.settings();
                    let zeit = Local::now().format("%A, %d.%m.%Y %H:%M").to_string();
                    let (antwort, ok) = state.brain.hintergrund_auftrag(&anweisung(&s.user_name, &aufgaben, &zeit)).await;
                    let antwort = antwort.trim().to_string();
                    crate::schnell::protokoll("herzschlag", &format!("{} Punkte geprüft: {}", aufgaben.len(), antwort.chars().take(160).collect::<String>()));
                    if ok && !antwort.is_empty() && !antwort.to_uppercase().starts_with("NICHTS") {
                        if state.handy.device() == Device::Handy {
                            let _ = state.handy.send(&antwort).await;
                        } else {
                            let _ = app.emit("nova-notice", Notice { kind: "herzschlag".into(), text: antwort });
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anweisung_enthaelt_liste_und_still_regel() {
        let a = anweisung("Varo", &["Mails prüfen".into()], "Mittwoch, 30.12.2026 10:00");
        assert!(a.contains("- Mails prüfen"));
        assert!(a.contains("NICHTS"));
        assert!(a.contains("Maus und Tastatur nicht"));
    }
}
