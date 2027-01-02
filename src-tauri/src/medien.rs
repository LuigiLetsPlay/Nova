//! Was läuft gerade wirklich? Liest Titel, Künstler und Zustand aus der Medienanzeige von Windows (dieselbe, die
//! beim Lautstärke-Regler erscheint) – für Spotify, Browser und jeden anderen Player. Meldet Spotify dort nichts
//! (das lässt sich in Spotify abschalten), hilft sein Fenstertitel: „Künstler - Titel“, solange etwas spielt.
//!
//! Damit sagt Nova nie mehr „läuft“, ohne nachgesehen zu haben.

use crate::desktop;
use nova_core::medien::{abspielknoepfe, aus_fenstertitel, bester_knopf, waehle, Laeuft};
use std::time::{Duration, Instant};

/// Das Spotify-Fenster (nur das Programm selbst, kein Browser-Tab mit „Spotify“ im Titel).
fn spotify_fenster() -> Option<desktop::WindowInfo> {
    desktop::imp::windows(&desktop::monitors()).into_iter().find(|w| w.app.to_lowercase() == "spotify")
}

/// Was läuft? Ok(None) = nichts, Err = weder Medienanzeige noch Spotify-Fenster lesbar.
pub fn laeuft() -> Result<Option<Laeuft>, String> {
    // Eigener kurzer Thread: Die Abfrage wartet auf Windows und braucht ihre eigene COM-Umgebung. Antwortet Windows
    // nicht, wartet Nova nicht ewig (dann zählt der Fenstertitel von Spotify).
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(imp::alle());
    });
    let anzeige = rx.recv_timeout(Duration::from_millis(2500)).unwrap_or_else(|_| Err("Die Medienanzeige von Windows antwortet nicht".into()));
    let spotify = spotify_fenster();
    let aus_titel = spotify.as_ref().and_then(|w| aus_fenstertitel(&w.title));
    match anzeige {
        Ok(mut liste) => {
            // Spotify spielt laut Fenstertitel, steht aber nicht in der Anzeige: dazunehmen
            if let Some(t) = aus_titel {
                if !liste.iter().any(|l| l.app == "Spotify") {
                    liste.insert(0, t);
                }
            }
            Ok(waehle(liste))
        }
        Err(e) => match (aus_titel, spotify) {
            (Some(t), _) => Ok(Some(t)),
            // Spotify ist offen und zeigt keinen Titel: Es läuft dort nichts
            (None, Some(_)) => Ok(None),
            (None, None) => Err(e),
        },
    }
}

/// Drückt in Spotify den Abspielknopf, dessen Beschriftung zum Wunsch passt (ohne Maus, ohne Spotify nach vorne zu
/// holen). Wartet, bis Spotify offen ist und die Treffer da sind. Gibt die Beschriftung zurück.
pub fn spotify_starten(suche: &str) -> Result<String, String> {
    // Spotify kann erst noch starten müssen (kalt dauert das einige Sekunden)
    let anfang = Instant::now();
    let fenster = loop {
        if let Some(w) = spotify_fenster() {
            break w;
        }
        if anfang.elapsed() > Duration::from_secs(12) {
            return Err("Spotify ist nicht aufgegangen.".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    let wunsch = suche.to_string();
    // Was Spotify an Abspielknöpfen zeigt, merkt sich Nova fürs Protokoll: Passt keiner, sieht man dort, wie sie heißen.
    let gesehen = std::sync::Arc::new(std::sync::Mutex::new((0usize, Vec::<String>::new())));
    let merk = gesehen.clone();
    let r = crate::hintergrund::knopf_waehlen(vec![fenster.id], 5000, move |namen| {
        if let Ok(mut g) = merk.lock() {
            *g = (namen.len(), abspielknoepfe(namen).into_iter().take(6).map(|n| n.chars().take(60).collect()).collect());
        }
        bester_knopf(&wunsch, namen)
    });
    match &r {
        Ok(k) => crate::schnell::protokoll("werkzeug", &format!("Spotify: „{k}“ gedrückt (Suche „{suche}“, {} ms)", anfang.elapsed().as_millis())),
        Err(e) => {
            let (zahl, namen) = gesehen.lock().map(|g| g.clone()).unwrap_or_default();
            let liste = if namen.is_empty() { "keiner zum Abspielen".to_string() } else { format!("zum Abspielen: {}", namen.join(" | ")) };
            crate::schnell::protokoll("blockiert", &format!("Spotify: kein Abspielknopf für „{suche}“ ({e}, {} ms; {zahl} Knöpfe gesehen, {liste})", anfang.elapsed().as_millis()));
        }
    }
    r
}

#[cfg(windows)]
mod imp {
    use nova_core::medien::{app_name, Laeuft};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Sitzung, GlobalSystemMediaTransportControlsSessionManager as Verwalter,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Zustand,
    };

    fn eine(s: &Sitzung) -> Option<Laeuft> {
        let eig = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let titel = eig.Title().map(|h| h.to_string()).unwrap_or_default();
        let kuenstler = eig.Artist().map(|h| h.to_string()).unwrap_or_default();
        let spielt = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|z| z == Zustand::Playing).unwrap_or(false);
        let app = s.SourceAppUserModelId().map(|h| app_name(&h.to_string())).unwrap_or_default();
        (!titel.trim().is_empty()).then_some(Laeuft { app, titel: titel.trim().to_string(), kuenstler: kuenstler.trim().to_string(), spielt })
    }

    /// Alle Programme, die Windows gerade als Player kennt; das „aktuelle“ zuerst.
    pub fn alle() -> Result<Vec<Laeuft>, String> {
        let v = Verwalter::RequestAsync().map_err(|e| format!("Medienanzeige: {e}"))?.join().map_err(|e| format!("Medienanzeige: {e}"))?;
        let mut out: Vec<Laeuft> = vec![];
        if let Some(l) = v.GetCurrentSession().ok().and_then(|s| eine(&s)) {
            out.push(l);
        }
        if let Ok(liste) = v.GetSessions() {
            for i in 0..liste.Size().unwrap_or(0) {
                if let Some(l) = liste.GetAt(i).ok().and_then(|s| eine(&s)) {
                    if !out.iter().any(|x| x.app == l.app && x.gleich(&l)) {
                        out.push(l);
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(not(windows))]
mod imp {
    use nova_core::medien::Laeuft;

    pub fn alle() -> Result<Vec<Laeuft>, String> {
        Err("Die Medienanzeige gibt es nur unter Windows.".into())
    }
}
