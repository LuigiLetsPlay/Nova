//! Stimm-Erkennung am PC (wie in der Handy-App, nichts geht ins Internet): Aus jedem Satz wird ein
//! „Stimmabdruck“ berechnet (Klangfarbe über MFCC-Merkmale). Beim Einlernen spricht er ein paar Sätze, danach
//! vergleicht Nova jeden gehörten Satz mit seinem Abdruck. Das hält andere Leute zuverlässig ab, ist aber kein
//! Sicherheitsschloss wie ein Passwort (eine Aufnahme seiner Stimme könnte es täuschen).

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

const RATE: f64 = 16_000.0;
const WIN: usize = 400; // 25 ms
const HOP: usize = 160; // 10 ms
const NFFT: usize = 512;
const MELS: usize = 26;
const CEPS: usize = 13;

/// Profil-Schlüssel im Gedächtnis
pub const PROFILE_KEY: &str = "_stimmabdruck_pc";

fn hz_to_mel(f: f64) -> f64 {
    2595.0 * (1.0 + f / 700.0).log10()
}
fn mel_to_hz(m: f64) -> f64 {
    700.0 * (10f64.powf(m / 2595.0) - 1.0)
}

fn mel_filters() -> Vec<Vec<f64>> {
    let (lo, hi) = (hz_to_mel(100.0), hz_to_mel(4000.0));
    let bins: Vec<usize> = (0..MELS + 2)
        .map(|i| (mel_to_hz(lo + (hi - lo) * i as f64 / (MELS + 1) as f64) / RATE * NFFT as f64) as usize)
        .collect();
    (0..MELS)
        .map(|m| {
            let (a, b, c) = (bins[m], bins[m + 1], bins[m + 2]);
            (0..=NFFT / 2)
                .map(|k| {
                    if k >= a && k < b {
                        (k - a) as f64 / (b - a).max(1) as f64
                    } else if k >= b && k <= c {
                        (c - k) as f64 / (c - b).max(1) as f64
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect()
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        for i in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (ur, ui) = (re[i + k], im[i + k]);
                let (xr, xi) = (re[i + k + len / 2], im[i + k + len / 2]);
                let vr = xr * wr - xi * wi;
                let vi = xr * wi + xi * wr;
                re[i + k] = ur + vr;
                im[i + k] = ui + vi;
                re[i + k + len / 2] = ur - vr;
                im[i + k + len / 2] = ui - vi;
            }
        }
        len <<= 1;
    }
}

/// Merkmale eines Satzes (16 kHz, mono): Mittelwert und Streuung von 12 MFCCs aus den lauten Stellen.
/// None = zu kurz.
pub fn features(pcm: &[i16]) -> Option<Vec<f64>> {
    let window: Vec<f64> = (0..WIN).map(|i| 0.54 - 0.46 * (2.0 * PI * i as f64 / (WIN - 1) as f64).cos()).collect();
    let filters = mel_filters();
    let mut frames: Vec<(f64, [f64; CEPS])> = Vec::new();
    let mut pos = 0;
    while pos + WIN <= pcm.len() {
        let mut re = vec![0.0; NFFT];
        let mut im = vec![0.0; NFFT];
        let mut energy = 0.0;
        for i in 0..WIN {
            let prev = if pos + i > 0 { pcm[pos + i - 1] as f64 } else { 0.0 };
            let x = (pcm[pos + i] as f64 - 0.97 * prev) * window[i];
            re[i] = x;
            energy += x * x;
        }
        fft(&mut re, &mut im);
        let power: Vec<f64> = (0..=NFFT / 2).map(|k| (re[k] * re[k] + im[k] * im[k]) / NFFT as f64).collect();
        let log_mel: Vec<f64> = filters
            .iter()
            .map(|f| f.iter().zip(&power).map(|(a, b)| a * b).sum::<f64>().max(1e-6).ln())
            .collect();
        let mut c = [0.0; CEPS];
        for (q, cq) in c.iter_mut().enumerate() {
            *cq = (0..MELS).map(|m| log_mel[m] * (PI * q as f64 * (m as f64 + 0.5) / MELS as f64).cos()).sum();
        }
        frames.push((energy, c));
        pos += HOP;
    }
    if frames.len() < 40 {
        return None;
    }
    // nur die lauteren 60 % (Sprache, nicht die Pausen)
    let mut energies: Vec<f64> = frames.iter().map(|f| f.0).collect();
    energies.sort_by(|a, b| a.total_cmp(b));
    let cut = energies[frames.len() * 2 / 5];
    let voiced: Vec<&[f64; CEPS]> = frames.iter().filter(|f| f.0 >= cut).map(|f| &f.1).collect();
    if voiced.len() < 25 {
        return None;
    }
    let mut out = vec![0.0; 2 * (CEPS - 1)];
    for q in 1..CEPS {
        let mean = voiced.iter().map(|v| v[q]).sum::<f64>() / voiced.len() as f64;
        let var = voiced.iter().map(|v| (v[q] - mean).powi(2)).sum::<f64>() / voiced.len() as f64;
        out[q - 1] = mean;
        out[CEPS - 1 + q - 1] = var.sqrt();
    }
    Some(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub mean: Vec<f64>,
    pub scale: Vec<f64>,
    pub threshold: f64,
}

impl Profile {
    pub fn distance(&self, f: &[f64]) -> f64 {
        let n = f.len().min(self.mean.len()).max(1);
        ((0..n).map(|i| ((f[i] - self.mean[i]) / self.scale[i]).powi(2)).sum::<f64>() / n as f64).sqrt()
    }
}

/// Aus mehreren eingelernten Sätzen ein Profil bauen (mindestens drei).
pub fn enroll(samples: &[Vec<f64>]) -> Option<Profile> {
    if samples.len() < 3 {
        return None;
    }
    let dim = samples[0].len();
    let n = samples.len() as f64;
    let mean: Vec<f64> = (0..dim).map(|d| samples.iter().map(|s| s[d]).sum::<f64>() / n).collect();
    // Streuung je Merkmal, mit Untergrenze (sonst wird ein zufällig ruhiges Merkmal überbewertet)
    let spread: Vec<f64> =
        (0..dim).map(|d| (samples.iter().map(|s| (s[d] - mean[d]).powi(2)).sum::<f64>() / n).sqrt()).collect();
    let mut sorted = spread.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let floor = sorted[dim / 2];
    let scale: Vec<f64> =
        (0..dim).map(|i| spread[i].max(floor) + 0.15 * if i < dim / 2 { 1.0 } else { 0.5 }).collect();
    let p0 = Profile { mean, scale, threshold: 0.0 };
    // Schwelle: großzügig über der Abweichung seiner eigenen Sätze
    let own = samples.iter().map(|s| p0.distance(s)).fold(0.0, f64::max);
    Some(Profile { threshold: (own * 1.8).max(1.6), ..p0 })
}

/// Ist das die eingelernte Stimme? (true, wenn kein Profil oder der Satz zu kurz zum Prüfen ist)
pub fn matches(profile: Option<&Profile>, pcm: &[i16]) -> (bool, f64) {
    let Some(p) = profile else { return (true, 0.0) };
    let Some(f) = features(pcm) else { return (true, 0.0) };
    let d = p.distance(&f);
    (d <= p.threshold, d)
}

/// Werkzeug und Wissen für Nova: Er erkennt seine Stimme (Stimmabdruck) und kann das Einlernen starten.
pub struct StimmePlugin {
    pub memory: crate::memory::Memory,
    pub settings: std::sync::Arc<std::sync::RwLock<crate::settings::Settings>>,
    pub settings_path: std::path::PathBuf,
    /// Startet das Einlernen in der Oberfläche (fünf Sätze sprechen)
    pub start_enroll: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl StimmePlugin {
    fn enrolled(&self) -> bool {
        self.memory.get_profile(PROFILE_KEY).is_some_and(|s| serde_json::from_str::<Profile>(&s).is_ok())
    }
    fn lock_on(&self) -> bool {
        self.settings.read().map(|s| s.voice_lock).unwrap_or(false)
    }
}

#[async_trait::async_trait]
impl crate::tools::Plugin for StimmePlugin {
    fn name(&self) -> &str {
        "stimme"
    }

    fn tools(&self) -> Vec<serde_json::Value> {
        vec![crate::tools::tool(
            "stimmerkennung",
            "Deine Stimmerkennung am PC (Stimmabdruck seiner Stimme, bleibt auf dem PC). aktion: einlernen (startet \
             das Einlernen: er spricht fünf Sätze, die am Bildschirm stehen), an (nur noch auf ihn hören), aus, \
             status. Am Handy gibt es das auch (dort in der Nova-App „Stimme einlernen“).",
            serde_json::json!({"aktion": {"type": "string", "enum": ["einlernen", "an", "aus", "status"]}}),
            &["aktion"],
        )]
    }

    fn handle(&self, _name: &str, args: &serde_json::Value) -> Result<String, crate::tools::ToolError> {
        let set = |on: bool| -> Result<(), crate::tools::ToolError> {
            let mut s = self.settings.write().unwrap_or_else(|e| e.into_inner());
            s.voice_lock = on;
            s.save(&self.settings_path).map_err(|e| crate::tools::ToolError::new(e.to_string()))
        };
        Ok(match args["aktion"].as_str().unwrap_or("status") {
            "einlernen" => {
                (self.start_enroll)();
                "Einlernen läuft: Sag ihm, er soll die fünf Sätze vorlesen, die am Bildschirm erscheinen. Danach hörst \
                 du nur noch auf ihn."
                    .into()
            }
            "an" if !self.enrolled() => "Noch kein Stimmabdruck. Erst einlernen (aktion einlernen).".into(),
            "an" => {
                set(true)?;
                "Stimmerkennung an: Befehle von fremden Stimmen ignorierst du.".into()
            }
            "aus" => {
                set(false)?;
                "Stimmerkennung aus: du reagierst auf jede Stimme.".into()
            }
            _ => self.context(),
        })
    }

    fn context(&self) -> String {
        match (self.enrolled(), self.lock_on()) {
            (true, true) => "Stimmerkennung: Du kennst seine Stimme (Stimmabdruck) und reagierst am PC nur auf ihn. \
                             Fremde Stimmen ignorierst du."
                .into(),
            (true, false) => "Stimmerkennung: Sein Stimmabdruck ist eingelernt, aber ausgeschaltet (stimmerkennung an)."
                .into(),
            _ => "Stimmerkennung: Du kannst seine Stimme erkennen, sobald er sie einmal eingelernt hat. Fragt er danach, \
                  biete es an und starte es mit stimmerkennung einlernen."
                .into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Künstliche „Stimme“: Grundton mit Obertönen, deren Stärke die Klangfarbe bestimmt.
    fn voice(f0: f64, tilt: f64, seed: u32, secs: f64) -> Vec<i16> {
        let n = (secs * RATE) as usize;
        let mut rng = seed.wrapping_mul(2654435761);
        (0..n)
            .map(|i| {
                let t = i as f64 / RATE;
                let vib = 1.0 + 0.01 * (t * 5.0 + seed as f64).sin();
                let env = 0.6 + 0.4 * (t * 3.0).sin().abs();
                let mut s = 0.0;
                for h in 1..12 {
                    s += (2.0 * PI * f0 * vib * h as f64 * t).sin() * (h as f64).powf(-tilt);
                }
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let noise = (rng as f64 / u32::MAX as f64 - 0.5) * 0.02;
                ((s * env * 0.2 + noise) * 12000.0) as i16
            })
            .collect()
    }

    #[test]
    fn owner_matches_stranger_does_not() {
        assert!(features(&[0; 1000]).is_none(), "zu kurz");
        let samples: Vec<Vec<f64>> =
            (0..5).map(|i| features(&voice(120.0 + i as f64 * 2.0, 1.0, i, 1.5)).unwrap()).collect();
        let p = enroll(&samples).unwrap();
        assert!(matches(Some(&p), &voice(123.0, 1.0, 9, 1.5)).0, "eigene Stimme");
        let (ok, d) = matches(Some(&p), &voice(230.0, 2.2, 3, 1.5));
        assert!(!ok, "fremde Stimme, Abstand {d} bei Schwelle {}", p.threshold);
        assert!(matches(None, &voice(230.0, 2.2, 3, 1.5)).0, "ohne Profil hört Nova auf alle");
        let json = serde_json::to_string(&p).unwrap();
        let back: Profile = serde_json::from_str(&json).unwrap();
        assert!((back.threshold - p.threshold).abs() < 1e-9 && back.mean.len() == p.mean.len());
        assert!(enroll(&samples[..2]).is_none());

        use crate::tools::Plugin;
        let dir = tempfile::tempdir().unwrap();
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let st = started.clone();
        let plug = StimmePlugin {
            memory: crate::memory::Memory::new(crate::db::Db::in_memory().unwrap()),
            settings: Default::default(),
            settings_path: dir.path().join("s.json"),
            start_enroll: std::sync::Arc::new(move || st.store(true, std::sync::atomic::Ordering::SeqCst)),
        };
        assert!(plug.context().contains("einlernen"));
        assert!(plug.handle("stimmerkennung", &serde_json::json!({"aktion": "an"})).unwrap().contains("Noch kein"));
        plug.handle("stimmerkennung", &serde_json::json!({"aktion": "einlernen"})).unwrap();
        assert!(started.load(std::sync::atomic::Ordering::SeqCst));
        plug.memory.set_profile(PROFILE_KEY, &json).unwrap();
        plug.handle("stimmerkennung", &serde_json::json!({"aktion": "an"})).unwrap();
        assert!(plug.context().contains("nur auf ihn"));
    }
}
