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

/// Die ersten 24 Merkmale sind die Klangfarbe, danach (falls messbar) die Tonhöhe als ln(Hz).
pub const TIMBRE: usize = 2 * (CEPS - 1);
/// Mindest-Spielraum der Tonhöhe (ln): ~25 %. Männer- und Frauenstimmen liegen meist 50–80 % auseinander.
const PITCH_MIN: f64 = 0.22;

/// Profil-Schlüssel im Gedächtnis
pub const PROFILE_KEY: &str = "_stimmabdruck_pc";
/// Fingerabdrücke seiner Stimme aus dem neuronalen Modell
pub const EMB_KEY: &str = "_stimm_emb_proben";
const MAX_EMBS: usize = 40;
/// Ähnlichkeit zum Mittel seiner Fingerabdrücke (1 = gleich): ab hier sicher er (wird dazugelernt) / er / knapp daneben.
/// Übliche Werte für dieses Modell; am echten Mikrofon noch nicht nachgemessen.
const EMB_SICHER: f64 = 0.62;
const EMB_ER: f64 = 0.50;
const EMB_NAH: f64 = 0.36;

/// Bringt einen Fingerabdruck auf Länge 1. None bei leerem oder kaputtem Vektor.
pub fn norm(v: &[f64]) -> Option<Vec<f64>> {
    let l = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    (v.len() >= 16 && l.is_finite() && l > 1e-9).then(|| v.iter().map(|x| x / l).collect())
}

/// Ähnlichkeit zweier Fingerabdrücke (−1 … 1).
pub fn kosinus(a: &[f64], b: &[f64]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa <= 0.0 || bb <= 0.0 { 0.0 } else { ab / (aa.sqrt() * bb.sqrt()) }
}

/// Mittel mehrerer Fingerabdrücke (nur gleich lange zählen).
pub fn mitte(alle: &[Vec<f64>]) -> Option<Vec<f64>> {
    let n = alle.first()?.len();
    let passend: Vec<&Vec<f64>> = alle.iter().filter(|e| e.len() == n).collect();
    let mut m = vec![0.0; n];
    for e in &passend {
        for (i, x) in e.iter().enumerate() {
            m[i] += x;
        }
    }
    norm(&m.iter().map(|x| x / passend.len() as f64).collect::<Vec<_>>())
}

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
    if let Some(f0) = pitch(pcm) {
        out.push(f0);
    }
    Some(out)
}

/// Tonhöhe des Satzes: Median von ln(Grundton) über die stimmhaften Stellen (50–400 Hz, Autokorrelation).
/// Die Klangfarbe allein verwechselt Stimmen leicht; die Tonhöhe trennt z. B. ihn sicher von seiner Freundin.
pub fn pitch(pcm: &[i16]) -> Option<f64> {
    const PW: usize = 640; // 40 ms
    const MINLAG: usize = 40; // 400 Hz
    const MAXLAG: usize = 320; // 50 Hz
    let x: Vec<f64> = pcm.iter().map(|&v| v as f64).collect();
    let mut frames: Vec<(f64, usize)> = Vec::new();
    let mut pos = 0;
    while pos + PW + MAXLAG <= x.len() {
        let seg = &x[pos..pos + PW + MAXLAG];
        let mean = seg.iter().sum::<f64>() / seg.len() as f64;
        let seg: Vec<f64> = seg.iter().map(|v| v - mean).collect();
        let e0: f64 = seg[..PW].iter().map(|v| v * v).sum();
        if e0 > 1.0 {
            let mut best = (0.0, 0usize);
            let mut r = vec![0.0; MAXLAG + 1];
            for (lag, rl) in r.iter_mut().enumerate().skip(MINLAG) {
                let mut c = 0.0;
                let mut el = 0.0;
                for i in 0..PW {
                    c += seg[i] * seg[i + lag];
                    el += seg[i + lag] * seg[i + lag];
                }
                *rl = c / (e0 * el).sqrt().max(1e-9);
                if *rl > best.0 {
                    best = (*rl, lag);
                }
            }
            if best.0 > 0.5 {
                // kleinste Verzögerung mit fast gleich starkem Gipfel (sonst landet man eine Oktave zu tief)
                let lag = (MINLAG..=best.1).find(|&l| r[l] >= 0.9 * best.0 && (l == MAXLAG || r[l] >= r[l + 1]) && r[l] >= r[l - 1]).unwrap_or(best.1);
                frames.push((e0, lag));
            }
        }
        pos += 2 * HOP;
    }
    if frames.len() < 12 {
        return None;
    }
    // nur die lauteren Stellen
    let mut en: Vec<f64> = frames.iter().map(|f| f.0).collect();
    en.sort_by(|a, b| a.total_cmp(b));
    let cut = en[frames.len() / 3];
    let mut f0: Vec<f64> = frames.iter().filter(|f| f.0 >= cut).map(|f| (RATE / f.1 as f64).ln()).collect();
    f0.sort_by(|a, b| a.total_cmp(b));
    Some(f0[f0.len() / 2])
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub mean: Vec<f64>,
    pub scale: Vec<f64>,
    pub threshold: f64,
    /// Tonhöhe seiner Stimme: (Mittel, Streuung) von ln(Hz); fehlt bei alten Abdrücken
    #[serde(default)]
    pub pitch: Option<(f64, f64)>,
}

impl Profile {
    /// Passt die Tonhöhe (Spielraum × factor)? Ohne Messung: ja.
    pub fn pitch_ok(&self, f: &[f64], factor: f64) -> bool {
        match (self.pitch, f.get(TIMBRE)) {
            (Some((m, sd)), Some(v)) => (v - m).abs() <= (3.0 * sd).max(PITCH_MIN) * factor,
            _ => true,
        }
    }

    pub fn distance(&self, f: &[f64]) -> f64 {
        let n = f.len().min(self.mean.len()).min(TIMBRE).max(1);
        ((0..n).map(|i| ((f[i] - self.mean[i]) / self.scale[i]).powi(2)).sum::<f64>() / n as f64).sqrt()
    }
}

/// Aus mehreren eingelernten Sätzen ein Profil bauen (mindestens drei).
pub fn enroll(samples: &[Vec<f64>]) -> Option<Profile> {
    if samples.len() < 3 {
        return None;
    }
    if samples.iter().any(|s| s.len() < TIMBRE) {
        return None;
    }
    let dim = TIMBRE;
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
    let pitches: Vec<f64> = samples.iter().filter_map(|s| s.get(TIMBRE).copied()).collect();
    let pitch = (pitches.len() >= 3).then(|| {
        let m = pitches.iter().sum::<f64>() / pitches.len() as f64;
        let sd = (pitches.iter().map(|p| (p - m).powi(2)).sum::<f64>() / pitches.len() as f64).sqrt();
        (m, sd.max(0.04))
    });
    let p0 = Profile { mean, scale, threshold: 0.0, pitch };
    // Schwelle über der Abweichung seiner eigenen Sätze (seit 0.21 enger: fremde Stimmen kamen zu leicht durch)
    let own = samples.iter().map(|s| p0.distance(s)).fold(0.0, f64::max);
    Some(Profile { threshold: (own * 1.8).max(1.9), ..p0 })
}

/// Ist das die eingelernte Stimme? (true, wenn kein Profil oder der Satz zu kurz zum Prüfen ist)
pub fn matches(profile: Option<&Profile>, pcm: &[i16]) -> (bool, f64) {
    let Some(p) = profile else { return (true, 0.0) };
    let Some(f) = features(pcm) else { return (true, 0.0) };
    let d = p.distance(&f);
    (d <= p.threshold && p.pitch_ok(&f, 1.0), d)
}

/// Proben seiner Stimme (Einlernen + was Nova beim Benutzen sicher als ihn erkannt hat)
pub const SAMPLES_KEY: &str = "_stimmabdruck_proben";
/// Andere Menschen, deren Stimme Nova kennt
pub const PEOPLE_KEY: &str = "_stimmen_personen";
/// Zwischen Schwelle und Schwelle×SOFT gilt eine Stimme noch als seine (nur nicht zum Lernen)
const SOFT: f64 = 1.2;
/// Nur so sicher erkannte Sätze lernt Nova als seine dazu (sonst schleicht sich eine fremde Stimme ein)
const LEARN: f64 = 0.85;
/// Abstand, bis zu dem eine fremde Stimme als bekannte Person gilt
const GUEST_MAX: f64 = 2.6;
const MAX_SAMPLES: usize = 60;
/// Bis zu diesem Vielfachen der Schwelle darf „ich bin's“ eine Stimme als seine dazulernen
const CLAIM_MAX: f64 = 2.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Person {
    pub name: String,
    #[serde(default)]
    pub samples: Vec<Vec<f64>>,
    #[serde(default)]
    pub notizen: Vec<String>,
    #[serde(default)]
    pub zuletzt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    /// er selbst
    Owner,
    /// eine bekannte andere Person
    Guest(String),
    /// eine fremde Stimme
    Unknown,
}

/// Wer spricht? Lernt dabei seine Stimme weiter und erkennt bekannte Personen.
pub struct Voices {
    pub memory: crate::memory::Memory,
    /// Merkmale der letzten unbekannten Stimme (für stimme_zuordnen)
    pub last_unknown: std::sync::Mutex<Option<Vec<f64>>>,
}

impl Voices {
    pub fn new(memory: crate::memory::Memory) -> Self {
        Self { memory, last_unknown: Default::default() }
    }

    pub fn profile(&self) -> Option<Profile> {
        self.memory.get_profile(PROFILE_KEY).and_then(|s| serde_json::from_str(&s).ok())
    }

    fn samples(&self) -> Vec<Vec<f64>> {
        self.memory.get_profile(SAMPLES_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn people(&self) -> Vec<Person> {
        self.memory.get_profile(PEOPLE_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    // ---------- Stimm-Fingerabdruck aus dem neuronalen Modell (CAM++, läuft in der Oberfläche) ----------

    /// Gespeicherte Fingerabdrücke seiner Stimme (je Satz 512 Zahlen, auf Länge 1 gebracht).
    pub fn embs(&self) -> Vec<Vec<f64>> {
        self.memory.get_profile(EMB_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn emb_anzahl(&self) -> usize {
        self.embs().len()
    }

    /// Einlernen: ersetzt die gespeicherten Fingerabdrücke (mindestens drei brauchbare Sätze).
    pub fn emb_einlernen(&self, neu: &[Vec<f64>]) -> bool {
        let gut: Vec<Vec<f64>> = neu.iter().filter_map(|e| norm(e)).collect();
        if gut.len() < 3 {
            return false;
        }
        self.memory.set_profile(EMB_KEY, &serde_json::to_string(&gut).unwrap_or_default()).is_ok()
    }

    /// Sicher er: Fingerabdruck dazulernen (höchstens `MAX_EMBS`, die ältesten fallen raus).
    fn emb_lernen(&self, e: Vec<f64>) {
        let mut alle = self.embs();
        alle.push(e);
        if alle.len() > MAX_EMBS {
            let weg = alle.len() - MAX_EMBS;
            alle.drain(0..weg);
        }
        let _ = self.memory.set_profile(EMB_KEY, &serde_json::to_string(&alle).unwrap_or_default());
    }

    /// Wer spricht? Mit Fingerabdruck (falls die Oberfläche einen liefert und er eingelernt ist) – das ist deutlich
    /// treffsicherer als der alte Klang-Abdruck. Sonst wie `identify`. Zweiter Wert: Abstand (0 = gleich).
    pub fn identify_mit(&self, pcm: &[i16], emb: Option<&[f64]>) -> (Who, f64, bool) {
        let gespeichert = self.embs();
        let (Some(e), true) = (emb.and_then(norm), gespeichert.len() >= 3) else {
            let (wer, d) = self.identify(pcm);
            let nah = matches!(wer, Who::Unknown) && self.profile().is_some_and(|p| d <= p.threshold * 1.6);
            return (wer, d, nah);
        };
        let Some(m) = mitte(&gespeichert) else { return (Who::Owner, 0.0, false) };
        let aehnlich = kosinus(&e, &m);
        let abstand = 1.0 - aehnlich;
        if aehnlich >= EMB_SICHER {
            self.emb_lernen(e);
            return (Who::Owner, abstand, false);
        }
        if aehnlich >= EMB_ER {
            return (Who::Owner, abstand, false);
        }
        // Nicht er: vielleicht eine bekannte Person (über den Klang-Abdruck)
        if let (Who::Guest(n), _) = self.identify(pcm) {
            return (Who::Guest(n), abstand, false);
        }
        (Who::Unknown, abstand, aehnlich >= EMB_NAH)
    }

    /// Eine gespeicherte Person samt Stimmproben löschen. true, wenn es sie gab.
    pub fn forget(&self, name: &str) -> bool {
        let mut p = self.people();
        let before = p.len();
        p.retain(|x| !x.name.eq_ignore_ascii_case(name.trim()));
        if p.len() == before {
            return false;
        }
        self.save_people(&p);
        true
    }

    fn save_people(&self, p: &[Person]) {
        let _ = self.memory.set_profile(PEOPLE_KEY, &serde_json::to_string(p).unwrap_or_default());
    }

    /// Einlernen: Abdruck aus den Sätzen (plus schon Gelerntem, falls vorhanden) neu bauen.
    pub fn enroll(&self, new: &[Vec<f64>]) -> Option<Profile> {
        let p = enroll(new)?;
        let _ = self.memory.set_profile(PROFILE_KEY, &serde_json::to_string(&p).ok()?);
        let _ = self.memory.set_profile(SAMPLES_KEY, &serde_json::to_string(new).ok()?);
        Some(p)
    }

    /// Sicher als er erkannt: Probe aufheben und den Abdruck ab und zu neu berechnen (so wird er immer besser,
    /// auch bei anderem Mikrofon, Tageszeit oder Stimmung).
    fn learn_owner(&self, f: Vec<f64>) {
        let mut all = self.samples();
        all.push(f);
        if all.len() > MAX_SAMPLES {
            let cut = all.len() - MAX_SAMPLES;
            all.drain(0..cut);
        }
        if all.len().is_multiple_of(5) {
            if let Some(p) = enroll(&all) {
                let _ = self.memory.set_profile(PROFILE_KEY, &serde_json::to_string(&p).unwrap_or_default());
            }
        }
        let _ = self.memory.set_profile(SAMPLES_KEY, &serde_json::to_string(&all).unwrap_or_default());
    }

    /// Wer spricht? (ohne Abdruck oder bei zu kurzem Satz: er)
    pub fn identify(&self, pcm: &[i16]) -> (Who, f64) {
        let Some(owner) = self.profile() else { return (Who::Owner, 0.0) };
        let Some(f) = features(pcm) else { return (Who::Owner, 0.0) };
        let d = owner.distance(&f);
        // andere Tonhöhe: sicher nicht er, egal wie ähnlich die Klangfarbe ist
        let pitch_ok = owner.pitch_ok(&f, 1.0);
        if pitch_ok && d <= owner.threshold * LEARN && owner.pitch_ok(&f, 0.8) {
            self.learn_owner(f);
            return (Who::Owner, d);
        }
        if pitch_ok && d <= owner.threshold * SOFT {
            return (Who::Owner, d);
        }
        // Bekannte Person?
        let mut people = self.people();
        let best = people
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.samples.is_empty())
            .map(|(i, p)| {
                let n = p.samples.len() as f64;
                let mean: Vec<f64> = (0..TIMBRE).map(|k| p.samples.iter().map(|x| x.get(k).copied().unwrap_or(0.0)).sum::<f64>() / n).collect();
                let ps: Vec<f64> = p.samples.iter().filter_map(|x| x.get(TIMBRE).copied()).collect();
                let pitch = (!ps.is_empty()).then(|| (ps.iter().sum::<f64>() / ps.len() as f64, 0.05));
                let g = Profile { mean, scale: owner.scale.clone(), threshold: 0.0, pitch };
                (i, if g.pitch_ok(&f, 1.0) { g.distance(&f) } else { f64::MAX })
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, gd)) = best.filter(|(_, gd)| *gd <= GUEST_MAX) {
            let p = &mut people[i];
            p.samples.push(f);
            if p.samples.len() > 20 {
                p.samples.remove(0);
            }
            p.zuletzt = chrono::Local::now().format("%Y-%m-%d").to_string();
            let name = p.name.clone();
            self.save_people(&people);
            return (Who::Guest(name), gd);
        }
        *self.last_unknown.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
        // ganz andere Tonhöhe: auf keinen Fall „knapp daneben“
        (Who::Unknown, if pitch_ok { d } else { d.max(owner.threshold * 10.0) })
    }

    /// Die „fremde“ Stimme sagt, sie sei er selbst. Liegt sie noch halbwegs nah an seinem Abdruck (z. B. erkältet,
    /// anderes Mikro), lernt Nova sie als seine Stimme dazu und baut den Abdruck sofort neu. Ganz andere Stimmen
    /// werden nicht übernommen (sonst könnte jeder einfach „ich bin's“ sagen).
    pub fn claim_owner(&self) -> Result<String, String> {
        let Some(f) = self.last_unknown.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return Ok("Alles klar, du bist es. (Ich habe gerade keine fremde Stimme gespeichert.)".into());
        };
        let Some(owner) = self.profile() else { return Ok("Alles klar.".into()) };
        let d = owner.distance(&f);
        if d > owner.threshold * CLAIM_MAX || !owner.pitch_ok(&f, 1.5) {
            *self.last_unknown.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
            return Err("Die Stimme klingt zu anders als sein Abdruck, ich übernehme sie nicht. Falls er es wirklich                         ist: Er soll die Stimme in den Einstellungen neu einlernen (oder sag stimmerkennung einlernen)."
                .into());
        }
        let mut all = self.samples();
        all.push(f);
        if all.len() > MAX_SAMPLES {
            let cut = all.len() - MAX_SAMPLES;
            all.drain(0..cut);
        }
        if let Some(p) = enroll(&all) {
            let _ = self.memory.set_profile(PROFILE_KEY, &serde_json::to_string(&p).unwrap_or_default());
        }
        let _ = self.memory.set_profile(SAMPLES_KEY, &serde_json::to_string(&all).unwrap_or_default());
        Ok("Er war es doch: Seine Stimme ist jetzt dazugelernt, beim nächsten Mal erkennst du ihn so auch. \
            Entschuldige dich kurz und mach mit seiner Bitte weiter (er soll sie nochmal sagen, falls es ein Befehl war)."
            .into())
    }

    /// Die zuletzt gehörte fremde Stimme bekommt einen Namen.
    pub fn assign(&self, name: &str) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Name fehlt.".into());
        }
        let f = self.last_unknown.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut people = self.people();
        let idx = match people.iter().position(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(i) => i,
            None => {
                people.push(Person { name: name.to_string(), ..Default::default() });
                people.len() - 1
            }
        };
        let had = f.is_some();
        if let Some(f) = f {
            people[idx].samples.push(f);
        }
        people[idx].zuletzt = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.save_people(&people);
        Ok(if had {
            format!("Stimme von {name} gespeichert. Beim nächsten Mal erkennst du {name}.")
        } else {
            format!("{name} gemerkt (noch keine Stimme gehört, die kommt beim nächsten Satz von {name}).")
        })
    }

    pub fn note(&self, name: &str, text: &str) -> Result<String, String> {
        let mut people = self.people();
        let Some(p) = people.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name.trim())) else {
            return Err(format!("{name} kenne ich noch nicht (erst stimme_zuordnen)."));
        };
        let text = text.trim().to_string();
        if !text.is_empty() && !p.notizen.contains(&text) {
            p.notizen.push(text);
            if p.notizen.len() > 15 {
                p.notizen.remove(0);
            }
        }
        self.save_people(&people);
        Ok("Gemerkt.".into())
    }

    /// Was Nova über eine Person weiß (für die Begrüßung)
    pub fn about(&self, name: &str) -> String {
        self.people()
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .map(|p| if p.notizen.is_empty() { "noch nichts".into() } else { p.notizen.join("; ") })
            .unwrap_or_default()
    }
}

/// Werkzeug und Wissen für Nova: Er erkennt seine Stimme (Stimmabdruck) und kann das Einlernen starten.
pub struct StimmePlugin {
    pub memory: crate::memory::Memory,
    pub voices: std::sync::Arc<Voices>,
    pub settings: std::sync::Arc<std::sync::RwLock<crate::settings::Settings>>,
    pub settings_path: std::path::PathBuf,
    /// Startet das Einlernen in der Oberfläche (acht Sätze sprechen)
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
             das Einlernen: er spricht acht Sätze, die am Bildschirm stehen), an (nur noch auf ihn hören), aus, \
             status. Am Handy gibt es das auch (dort in der Nova-App „Stimme einlernen“).",
            serde_json::json!({"aktion": {"type": "string", "enum": ["einlernen", "an", "aus", "status"]}}),
            &["aktion"],
        ),
        crate::tools::tool(
            "stimme_zuordnen",
            "Gibt der zuletzt gehörten fremden Stimme einen Namen (wenn sich jemand vorgestellt hat). Danach \
             erkennst du die Person an der Stimme wieder. Sagt die Stimme, sie sei er selbst (sein Name), gib \
             seinen Namen an: dann lernst du sie als seine Stimme dazu.",
            serde_json::json!({"name": {"type": "string"}}),
            &["name"],
        ),
        crate::tools::tool(
            "sprechstimme",
            "Wechselt, womit du sprichst: elevenlabs (die ElevenLabs-Stimme, solange Credits da sind) oder \
             kostenlos (gratis: zuerst die Google-Gemini-Stimme, sonst die Windows-Stimme). Mit google_stimme wählst du \
             die Google-Stimme: Charon (männlich, ruhig, Standard), Fenrir (männlich, kräftig), Orus (männlich, fest), \
             Puck (männlich, locker), Kore, Aoede, Leda, Sulafat (weiblich) oder aus. Spracherkennung schreibt Namen oft \
             falsch (\"Sharon\" = Charon). Gilt sofort; die Antwort sagt dir, ob die Google-Stimme wirklich bereit ist.",
            serde_json::json!({"stimme": {"type": "string", "enum": ["elevenlabs", "kostenlos"]},
                "google_stimme": {"type": "string", "description": "Charon, Fenrir, Orus, Puck, Kore, Aoede, Leda, Sulafat oder aus"}}),
            &["stimme"],
        ),
        crate::tools::tool(
            "person_merken",
            "Merkt sich etwas Harmloses über eine Person, deren Stimme du kennst (z. B. „Freund von ihm, spielt \
             Fußball“). Nichts sehr Privates.",
            serde_json::json!({"name": {"type": "string"}, "notiz": {"type": "string"}}),
            &["name", "notiz"],
        )]
    }

    fn handle(&self, name: &str, args: &serde_json::Value) -> Result<String, crate::tools::ToolError> {
        let arg = |k: &str| args[k].as_str().unwrap_or("").to_string();
        match name {
            "stimme_zuordnen" => {
                let user = self.settings.read().map(|s| s.user_name.clone()).unwrap_or_default();
                let n = arg("name");
                let me = n.trim().eq_ignore_ascii_case(user.trim()) || ["ich", "er selbst", "chef"].contains(&n.trim().to_lowercase().as_str());
                if !me {
                    return self.voices.assign(&n).map_err(crate::tools::ToolError::new);
                }
                // Eine fremde Stimme sagt „ich bin er“: das ist der klassische Trick, um an Nova zu kommen.
                // Darum begrenzt, protokolliert und bei zu anderer Stimme Alarm.
                use crate::wache::{wache, Stufe};
                static CLAIMS: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());
                let recent = {
                    let mut c = CLAIMS.lock().unwrap_or_else(|e| e.into_inner());
                    c.retain(|t| t.elapsed() < std::time::Duration::from_secs(3600));
                    c.push(std::time::Instant::now());
                    c.len()
                };
                if recent > 3 {
                    wache().melden(Stufe::Hoch, "stimme_ausgegeben", "fremde Stimme am Mikrofon", &format!("Eine fremde Stimme hat in einer Stunde {recent}-mal behauptet, {user} zu sein. Ich glaube es nicht mehr."));
                    return Err(crate::tools::ToolError::new(
                        "Zu viele Versuche. Ich übernehme keine Stimme mehr als seine; er soll sie in den Einstellungen neu einlernen.",
                    ));
                }
                let r = self.voices.claim_owner();
                match &r {
                    Ok(_) => wache().melden(Stufe::Mittel, "stimme_dazugelernt", "Mikrofon", &format!("Eine zunächst fremde Stimme hat gesagt, {user} zu sein, und klang ähnlich genug – als seine Stimme dazugelernt. Falls du das nicht warst: Stimme neu einlernen.")),
                    Err(_) => wache().melden(Stufe::Hoch, "stimme_ausgegeben", "fremde Stimme am Mikrofon", &format!("Jemand mit fremder Stimme hat behauptet, {user} zu sein. Abgelehnt.")),
                }
                return r.map_err(crate::tools::ToolError::new);
            }
            "person_merken" => {
                return self.voices.note(&arg("name"), &arg("notiz")).map_err(crate::tools::ToolError::new)
            }
            "sprechstimme" => {
                let free = arg("stimme").to_lowercase().contains("kosten") || arg("stimme").to_lowercase().contains("frei");
                let mut s = self.settings.write().unwrap_or_else(|e| e.into_inner());
                s.voice_engine = if free { "kostenlos" } else { "elevenlabs" }.into();
                let wahl = google_voice_name(&arg("google_stimme"));
                if let Some(v) = &wahl {
                    s.google_stimme = v.clone();
                }
                s.save(&self.settings_path).map_err(|e| crate::tools::ToolError::new(e.to_string()))?;
                let google = if s.frei_google_key.is_empty() {
                    " Die Google-Stimme ist aber noch nicht bereit: In meinen Einstellungen unter „Kostenlose KIs“ fehlt \
                     der Google-AI-Studio-Schlüssel (der im FreeLLMAPI-Dashboard zählt dafür nicht). Bis dahin klingt die \
                     kostenlose Stimme nach Windows."
                        .to_string()
                } else if s.google_stimme == "aus" {
                    " Die Google-Stimme ist ausgeschaltet, also Windows-Stimme.".to_string()
                } else {
                    format!(" Google-Stimme: {}.", s.google_stimme)
                };
                return Ok(if free {
                    format!("Ab jetzt sprichst du am PC und Handy kostenlos.{google}")
                } else if wahl.is_some() {
                    format!("ElevenLabs bleibt zuerst; ist es leer, kommt die Google-Stimme.{google}")
                } else {
                    "Ab jetzt wieder ElevenLabs (solange Credits da sind).".into()
                });
            }
            _ => {}
        }
        let set = |on: bool| -> Result<(), crate::tools::ToolError> {
            let mut s = self.settings.write().unwrap_or_else(|e| e.into_inner());
            s.voice_lock = on;
            s.save(&self.settings_path).map_err(|e| crate::tools::ToolError::new(e.to_string()))
        };
        Ok(match args["aktion"].as_str().unwrap_or("status") {
            "einlernen" => {
                (self.start_enroll)();
                "Einlernen läuft: Sag ihm, er soll die acht Sätze vorlesen, die am Bildschirm erscheinen. Danach hörst \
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
        let people = self.voices.people();
        let known = if people.is_empty() {
            String::new()
        } else {
            format!(
                " Stimmen, die du kennst: {}.",
                people
                    .iter()
                    .map(|p| if p.notizen.is_empty() { p.name.clone() } else { format!("{} ({})", p.name, p.notizen.join("; ")) })
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let base: String = match (self.enrolled(), self.lock_on()) {
            (true, true) => "Stimmerkennung: Du kennst seine Stimme (Stimmabdruck) und reagierst am PC nur auf ihn. \
                             Fremde Stimmen dürfen mit dir plaudern (du lernst sie kennen), aber keine Befehle geben."
                .into(),
            (true, false) => "Stimmerkennung: Sein Stimmabdruck ist eingelernt, aber ausgeschaltet (stimmerkennung an)."
                .into(),
            _ => "Stimmerkennung: Du kannst seine Stimme erkennen, sobald er sie einmal eingelernt hat. Fragt er danach, \
                  biete es an und starte es mit stimmerkennung einlernen."
                .into(),
        };
        base + &known
    }
}

/// Google-Stimmennamen tolerant erkennen ("Sharon" → Charon).
pub fn google_voice_name(raw: &str) -> Option<String> {
    let r = raw.trim().to_lowercase();
    if r.is_empty() {
        return None;
    }
    if r == "aus" || r == "keine" {
        return Some("aus".into());
    }
    const V: [(&str, &[&str]); 8] = [
        ("Charon", &["charon", "sharon", "scharon", "karon", "charlon"]),
        ("Fenrir", &["fenrir", "fenrier", "fenri"]),
        ("Orus", &["orus", "horus", "oros"]),
        ("Puck", &["puck", "pack", "pug"]),
        ("Kore", &["kore", "kora", "core", "korre"]),
        ("Aoede", &["aoede", "aöde", "oede"]),
        ("Leda", &["leda", "lena", "lieda"]),
        ("Sulafat", &["sulafat", "sulafad", "sula"]),
    ];
    V.iter().find(|(_, alias)| alias.iter().any(|a| r.contains(a))).map(|(n, _)| n.to_string())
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
        let mem = crate::memory::Memory::new(crate::db::Db::in_memory().unwrap());
        let plug = StimmePlugin {
            voices: std::sync::Arc::new(Voices::new(mem.clone())),
            memory: mem,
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

        // Wer spricht? Er, eine Fremde, dann kennt Nova sie.
        let v = &plug.voices;
        v.enroll(&samples).unwrap();
        assert_eq!(v.identify(&voice(121.0, 1.0, 7, 1.5)).0, Who::Owner);
        let lisa = voice(230.0, 2.2, 3, 1.5);
        assert_eq!(v.identify(&lisa).0, Who::Unknown);
        plug.handle("stimme_zuordnen", &serde_json::json!({"name": "Lisa"})).unwrap();
        assert_eq!(v.identify(&voice(232.0, 2.2, 5, 1.5)).0, Who::Guest("Lisa".into()));
        plug.handle("person_merken", &serde_json::json!({"name": "Lisa", "notiz": "spielt Volleyball"})).unwrap();
        assert!(v.about("lisa").contains("Volleyball"));
        assert!(plug.context().contains("Lisa (spielt Volleyball)"));

        // Eine ganz andere Stimme sagt „ich bin Varo“: wird nicht übernommen
        let thr = v.profile().unwrap().threshold;
        let (who, d) = v.identify(&voice(400.0, 3.5, 11, 1.5));
        if who == Who::Unknown && d > thr * CLAIM_MAX {
            assert!(plug.handle("stimme_zuordnen", &serde_json::json!({"name": "Varo"})).is_err());
        }
        // Er selbst, nur etwas anders (erkältet): „ich bin Varo“ lernt die Stimme dazu
        let prof = v.profile().unwrap();
        let k = thr * 1.6;
        let hoarse: Vec<f64> = prof.mean.iter().zip(&prof.scale).map(|(m, sc)| m + sc * k).collect();
        assert!(prof.distance(&hoarse) > thr * SOFT);
        *v.last_unknown.lock().unwrap() = Some(hoarse.clone());
        assert!(plug.handle("stimme_zuordnen", &serde_json::json!({"name": "varo"})).unwrap().contains("dazugelernt"));
        let last = v.samples().last().cloned().unwrap();
        assert!(last.iter().zip(&hoarse).all(|(a, b)| (a - b).abs() < 1e-9));
        assert!(v.people().iter().all(|p| p.name != "varo"), "er ist kein Gast");
    }

    #[test]
    fn google_voice_names_survive_speech_recognition() {
        assert_eq!(google_voice_name("die Sharon").as_deref(), Some("Charon"));
        assert_eq!(google_voice_name("Fenrir").as_deref(), Some("Fenrir"));
        assert_eq!(google_voice_name("aus").as_deref(), Some("aus"));
        assert_eq!(google_voice_name(""), None);
    }

    #[test]
    fn pitch_tells_him_from_his_girlfriend() {
        let f0 = pitch(&voice(120.0, 1.0, 1, 1.5)).unwrap().exp();
        assert!((f0 - 120.0).abs() < 8.0, "Tonhöhe {f0}");
        let f0 = pitch(&voice(210.0, 1.0, 1, 1.5)).unwrap().exp();
        assert!((f0 - 210.0).abs() < 12.0, "Tonhöhe {f0}");
        let samples: Vec<Vec<f64>> =
            (0..5).map(|i| features(&voice(118.0 + i as f64 * 3.0, 1.0, i, 1.5)).unwrap()).collect();
        let mem = crate::memory::Memory::new(crate::db::Db::in_memory().unwrap());
        let v = Voices::new(mem);
        let p = v.enroll(&samples).unwrap();
        assert!(p.pitch.is_some());
        assert_eq!(v.identify(&voice(122.0, 1.0, 8, 1.5)).0, Who::Owner);
        // gleiche Klangfarbe, aber höhere Stimme: nicht er, und auch nicht „knapp daneben“
        let (who, d) = v.identify(&voice(200.0, 1.0, 9, 1.5));
        assert_eq!(who, Who::Unknown);
        assert!(d > p.threshold * 2.0);
        // „ich bin Varo“ mit ihrer Stimme klappt nicht
        assert!(v.claim_owner().is_err());
        // alte Abdrücke ohne Tonhöhe funktionieren weiter
        let old: Profile = serde_json::from_str(r#"{"mean":[0.0],"scale":[1.0],"threshold":2.0}"#).unwrap();
        assert!(old.pitch.is_none() && old.pitch_ok(&[0.0; 25], 1.0));
    }
}

#[cfg(test)]
mod emb_tests {
    use super::*;

    fn richtung(seed: f64, n: usize) -> Vec<f64> {
        (0..n).map(|i| ((i as f64 + 1.0) * seed).sin()).collect()
    }

    #[test]
    fn fingerabdruck_erkennt_ihn_und_fremde() {
        let v = Voices::new(crate::memory::Memory::new(crate::db::Db::in_memory().unwrap()));
        let er = richtung(0.37, 64);
        let fremd = richtung(1.91, 64);
        // Ohne Einlernen: alter Weg (kein Abdruck = immer er)
        assert_eq!(v.identify_mit(&[], Some(&er)).0, Who::Owner);
        assert!(!v.emb_einlernen(&[er.clone(), vec![]]));
        let leicht = |k: f64| -> Vec<f64> { er.iter().enumerate().map(|(i, x)| x + k * ((i * 7) as f64).cos()).collect() };
        assert!(v.emb_einlernen(&[leicht(0.05), leicht(-0.05), leicht(0.08)]));
        assert_eq!(v.emb_anzahl(), 3);
        let (wer, abstand, _) = v.identify_mit(&[], Some(&leicht(0.1)));
        assert_eq!(wer, Who::Owner);
        assert!(abstand < 0.2);
        assert_eq!(v.emb_anzahl(), 4, "sicher erkannt wird dazugelernt");
        let (wer, abstand, nah) = v.identify_mit(&[], Some(&fremd));
        assert_eq!(wer, Who::Unknown);
        assert!(abstand > 0.6 && !nah);
        assert_eq!(v.emb_anzahl(), 4, "Fremde werden nie dazugelernt");
        assert!((kosinus(&er, &er) - 1.0).abs() < 1e-9 && kosinus(&er, &[]) == 0.0);
        assert!(norm(&[0.0; 64]).is_none() && mitte(&[]).is_none());
    }
}
