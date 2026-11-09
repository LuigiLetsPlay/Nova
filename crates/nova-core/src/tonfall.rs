//! Tonfall: Wie sagt er es? Lautstärke, Sprechtempo und Tonhöhe im Vergleich zu seinem eigenen Normalwert.
//! Daraus wird ein kurzer Hinweis für Nova („lauter und schneller als sonst, wirkt angespannt“). Die Deutung
//! (genervt, gestresst, Spaß) macht Nova zusammen mit den Worten; die Messung allein ist nur ein Hinweis.

use crate::memory::Memory;
use serde::{Deserialize, Serialize};

const KEY: &str = "_tonfall_basis";
const RATE: u32 = 16_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Messung {
    /// mittlere Lautstärke der gesprochenen Stellen (dBFS)
    pub db: f64,
    /// Wörter pro Sekunde Sprechzeit
    pub tempo: f64,
    /// ln(Grundton in Hz)
    pub pitch: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Basis {
    pub n: u32,
    pub db: f64,
    pub tempo: f64,
    pub pitch: f64,
    pub pitch_n: u32,
}

/// Misst einen Satz (16 kHz mono). None = zu kurz für eine Aussage.
pub fn messen(pcm: &[i16], woerter: usize) -> Option<Messung> {
    const FRAME: usize = RATE as usize / 50; // 20 ms
    let frames: Vec<f64> = pcm
        .chunks(FRAME)
        .filter(|c| c.len() == FRAME)
        .map(|c| {
            let e = c.iter().map(|&s| (s as f64 / 32768.0).powi(2)).sum::<f64>() / FRAME as f64;
            10.0 * (e.max(1e-12)).log10()
        })
        .collect();
    let peak = frames.iter().cloned().fold(f64::MIN, f64::max);
    // Gesprochen = höchstens 25 dB unter dem lautesten Moment und nicht im Rauschen
    let voiced: Vec<f64> = frames.into_iter().filter(|&d| d > peak - 25.0 && d > -55.0).collect();
    let secs = voiced.len() as f64 * 0.02;
    if secs < 0.6 || woerter < 3 {
        return None;
    }
    let db = voiced.iter().sum::<f64>() / voiced.len() as f64;
    Some(Messung { db, tempo: woerter as f64 / secs, pitch: crate::voiceprint::pitch(pcm) })
}

impl Basis {
    pub fn lernen(&mut self, m: &Messung) {
        // gleitender Mittelwert: anfangs schnell, später behutsam (seine Stimme ändert sich nicht über Nacht)
        let a = 1.0 / (self.n as f64 + 1.0).min(30.0);
        if self.n == 0 {
            self.db = m.db;
            self.tempo = m.tempo;
        } else {
            self.db += a * (m.db - self.db);
            self.tempo += a * (m.tempo - self.tempo);
        }
        if let Some(p) = m.pitch {
            let ap = 1.0 / (self.pitch_n as f64 + 1.0).min(30.0);
            self.pitch = if self.pitch_n == 0 { p } else { self.pitch + ap * (p - self.pitch) };
            self.pitch_n += 1;
        }
        self.n += 1;
    }

    /// Kurzer Hinweis, wenn er deutlich anders klingt als sonst. Leer = normal (oder noch zu wenig gehört).
    pub fn hinweis(&self, m: &Messung) -> String {
        if self.n < 5 {
            return String::new();
        }
        let laut = m.db - self.db;
        let tempo = m.tempo / self.tempo.max(0.1);
        let hoch = match (m.pitch, self.pitch_n >= 5) {
            (Some(p), true) => p - self.pitch,
            _ => 0.0,
        };
        let mut was = Vec::new();
        if laut > 5.0 {
            was.push("lauter");
        } else if laut < -6.0 {
            was.push("leiser");
        }
        if tempo > 1.25 {
            was.push("schneller");
        } else if tempo < 0.78 {
            was.push("langsamer");
        }
        if hoch > 0.10 {
            was.push("höher");
        } else if hoch < -0.08 {
            was.push("tiefer");
        }
        if was.is_empty() {
            return String::new();
        }
        let angespannt = (laut > 5.0) as u8 + (tempo > 1.25) as u8 + (hoch > 0.10) as u8;
        let schlapp = (laut < -6.0) as u8 + (tempo < 0.78) as u8 + (hoch < -0.08) as u8;
        let deutung = if angespannt >= 2 {
            "wirkt angespannt oder aufgedreht (gestresst, genervt oder gut gelaunt: entscheide mit seinen Worten)"
        } else if schlapp >= 2 {
            "wirkt müde oder erschöpft"
        } else if laut > 5.0 {
            "vielleicht genervt, aufgeregt oder es ist laut um ihn herum"
        } else if tempo > 1.25 {
            "wirkt eilig"
        } else if laut < -6.0 {
            "vielleicht müde, oder es soll leise sein"
        } else {
            "leicht anders als sonst"
        };
        let liste = match was.len() {
            1 => was[0].to_string(),
            n => format!("{} und {}", was[..n - 1].join(", "), was[n - 1]),
        };
        format!("[Tonfall, gemessen (nur ein Hinweis): {liste} als sonst, {deutung}. Pass deine Art darauf an, sprich es aber nur an, wenn es passt.]\n")
    }
}

/// Hinweis für die nächste Frage von ihm (wird beim Fragen abgeholt, gilt höchstens 20 Sekunden)
static NAECHSTER: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);

pub fn setzen(h: String) {
    *NAECHSTER.lock().unwrap_or_else(|e| e.into_inner()) = (!h.is_empty()).then(|| (h, std::time::Instant::now()));
}

pub fn nehmen() -> String {
    match NAECHSTER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        Some((h, t)) if t.elapsed().as_secs() < 20 => h,
        _ => String::new(),
    }
}

/// Satz messen, Hinweis bauen und dabei seinen Normalwert weiterlernen.
pub fn pruefen(memory: &Memory, pcm: &[i16], text: &str) -> String {
    let woerter = text.split_whitespace().count();
    let Some(m) = messen(pcm, woerter) else { return String::new() };
    let mut b: Basis = memory.get_profile(KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let h = b.hinweis(&m);
    b.lernen(&m);
    let _ = memory.set_profile(KEY, &serde_json::to_string(&b).unwrap_or_default());
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ton(hz: f64, amp: f64, secs: f64) -> Vec<i16> {
        (0..(secs * RATE as f64) as usize)
            .map(|i| ((i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin() * amp * 32767.0) as i16)
            .collect()
    }

    #[test]
    fn measures_loudness_tempo_and_pitch() {
        let m = messen(&ton(120.0, 0.3, 2.0), 6).unwrap();
        assert!((m.tempo - 3.0).abs() < 0.2, "{m:?}");
        assert!((m.pitch.unwrap().exp() - 120.0).abs() < 8.0, "{m:?}");
        assert!(messen(&ton(120.0, 0.3, 0.3), 6).is_none());
        assert!(messen(&ton(120.0, 0.3, 2.0), 2).is_none());
    }

    #[test]
    fn notices_when_he_is_loud_and_fast_or_tired() {
        let mut b = Basis::default();
        for _ in 0..8 {
            b.lernen(&messen(&ton(120.0, 0.1, 2.0), 6).unwrap());
        }
        assert_eq!(b.hinweis(&messen(&ton(122.0, 0.1, 2.0), 6).unwrap()), "", "normal = kein Hinweis");
        let stress = b.hinweis(&messen(&ton(140.0, 0.5, 1.4), 7).unwrap());
        assert!(stress.contains("lauter") && stress.contains("angespannt"), "{stress}");
        let muede = b.hinweis(&messen(&ton(105.0, 0.03, 3.0), 6).unwrap());
        assert!(muede.contains("leiser") && muede.contains("müde"), "{muede}");
    }

    #[test]
    fn no_hint_before_it_knows_him() {
        let mut b = Basis::default();
        b.lernen(&messen(&ton(120.0, 0.1, 2.0), 6).unwrap());
        assert_eq!(b.hinweis(&messen(&ton(140.0, 0.5, 1.0), 7).unwrap()), "");
    }
}
