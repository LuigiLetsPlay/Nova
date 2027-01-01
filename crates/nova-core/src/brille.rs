//! Hilfen für Nova auf der Brille (Meta Ray-Ban Display, Web-App `brille-web/`):
//! kleine Tonformate für den Briefkasten und die Frage, ob Nova dafür die Kamera braucht.
//!
//! Der kostenlose Briefkasten (ntfy.sh) erlaubt nur wenige und kleine Anhänge. Deshalb reist Sprache als
//! µ-law (8 Bit, 16 kHz): halb so groß wie WAV, für Sprache hört man kaum einen Unterschied.

use crate::settings::Settings;
use base64::Engine;

pub const ULAW_RATE: u32 = 16_000;
/// Größter Ton, der noch in eine Briefkasten-Nachricht passt (base64-Zeichen).
const MAX_TON_B64: usize = 900_000;

fn lin2ulaw(pcm: i16) -> u8 {
    const BIAS: i32 = 0x84;
    let mut s = pcm as i32;
    let sign = if s < 0 {
        s = -s;
        0x80
    } else {
        0
    };
    s = s.min(32_635) + BIAS;
    let mut exp = 7;
    let mut mask = 0x4000;
    while exp > 0 && s & mask == 0 {
        exp -= 1;
        mask >>= 1;
    }
    let mant = (s >> (exp + 3)) & 0x0f;
    !(sign | (exp << 4) | mant) as u8
}

fn ulaw2lin(u: u8) -> i16 {
    const BIAS: i32 = 0x84;
    let u = !u;
    let exp = ((u >> 4) & 7) as i32;
    let mant = (u & 0x0f) as i32;
    let s = (((mant << 3) + BIAS) << exp) - BIAS;
    (if u & 0x80 != 0 { -s } else { s }) as i16
}

/// PCM (16 Bit) und Abtastrate aus einer WAV-Datei. Nur unkomprimiert, ein oder zwei Kanäle (→ mono).
fn pcm_from_wav(wav: &[u8]) -> Option<(Vec<i16>, u32)> {
    if wav.len() < 44 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let (mut pos, mut rate, mut channels, mut bits, mut format) = (12usize, 0u32, 0u16, 0u16, 0u16);
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let len = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        if id == b"fmt " && body + 16 <= wav.len() {
            format = u16::from_le_bytes([wav[body], wav[body + 1]]);
            channels = u16::from_le_bytes([wav[body + 2], wav[body + 3]]);
            rate = u32::from_le_bytes(wav[body + 4..body + 8].try_into().ok()?);
            bits = u16::from_le_bytes([wav[body + 14], wav[body + 15]]);
        } else if id == b"data" {
            if format != 1 || bits != 16 || !(1..=2).contains(&channels) || rate == 0 {
                return None;
            }
            // Manche Programme schreiben beim Streamen eine zu große Länge: dann einfach bis zum Dateiende
            let end = body.saturating_add(len).min(wav.len());
            let step = 2 * channels as usize;
            let pcm = wav[body..end]
                .chunks_exact(step)
                .map(|c| {
                    let sum: i32 = c.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32).sum();
                    (sum / channels as i32) as i16
                })
                .collect();
            return Some((pcm, rate));
        }
        pos = body.saturating_add(len + (len & 1));
    }
    None
}

/// Auf 16 kHz bringen (beim Verkleinern wird gemittelt, damit nichts zischt).
fn auf_16k(pcm: &[i16], rate: u32) -> Vec<i16> {
    if rate == ULAW_RATE || pcm.is_empty() {
        return pcm.to_vec();
    }
    let f = rate as f64 / ULAW_RATE as f64;
    let n = (pcm.len() as f64 / f).floor() as usize;
    (0..n)
        .map(|i| {
            let a = (i as f64 * f) as usize;
            let b = (((i + 1) as f64 * f) as usize).clamp(a + 1, pcm.len());
            (pcm[a..b].iter().map(|s| *s as i64).sum::<i64>() / (b - a) as i64) as i16
        })
        .collect()
}

/// WAV → µ-law, 16 kHz, mono. None, wenn das keine einfache WAV-Datei ist.
pub fn ulaw_from_wav(wav: &[u8]) -> Option<Vec<u8>> {
    let (pcm, rate) = pcm_from_wav(wav)?;
    Some(auf_16k(&pcm, rate).into_iter().map(lin2ulaw).collect())
}

/// µ-law (16 kHz) → WAV (16 Bit), wie es die Spracherkennung erwartet.
pub fn wav_from_ulaw(ulaw: &[u8]) -> Vec<u8> {
    let pcm: Vec<u8> = ulaw.iter().flat_map(|u| ulaw2lin(*u).to_le_bytes()).collect();
    crate::voice::wav_from_pcm(&pcm, ULAW_RATE)
}

/// Braucht Nova für diese Bitte die Kamera der Brille? („Was siehst du?“, „Was steht da?“, „Mach ein Foto“)
pub fn will_sehen(text: &str) -> bool {
    let t = text.to_lowercase();
    const ZEICHEN: [&str; 22] = [
        "was siehst du",
        "was sehe ich",
        "siehst du das",
        "schau dir das",
        "schau mal",
        "guck mal",
        "guck dir",
        "sieh dir",
        "sieh mal",
        "mach ein foto",
        "mach mal ein foto",
        "mach ein bild",
        "was steht da",
        "was steht hier",
        "was steht dort",
        "was steht auf",
        "lies mir das vor",
        "lies das vor",
        "vor mir",
        "in meiner hand",
        "was halte ich",
        "was ist das hier",
    ];
    ZEICHEN.iter().any(|z| t.contains(z)) || t.trim_end_matches(['?', '.', '!', ' ']) == "was ist das"
}

/// Die Antwort mit Novas eigener Stimme für die Brille: (base64, Art). Art = "ulaw16" oder ein MIME-Typ (MP3).
/// None, wenn gerade keine Stimme geht oder der Ton zu groß für den Briefkasten wäre; dann liest die Brille selbst vor.
pub async fn ton(s: &Settings, text: &str) -> Option<(String, String)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let (audio, mime) = tokio::time::timeout(std::time::Duration::from_secs(25), crate::voice::speak_any(s, text, false)).await.ok()?.ok()?;
    let (daten, art) = match mime {
        "audio/wav" => (b64.encode(ulaw_from_wav(&audio)?), "ulaw16".to_string()),
        m => (b64.encode(audio), m.to_string()),
    };
    (daten.len() <= MAX_TON_B64).then_some((daten, art))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ulaw_hin_und_zurueck() {
        for s in [0i16, 1, -1, 100, -100, 1000, -1000, 12345, -12345, 32767, -32768] {
            let back = ulaw2lin(lin2ulaw(s)) as i32;
            // µ-law ist grob, aber nie weiter weg als etwa 3 % (leise Werte: wenige Stufen)
            assert!((back - s as i32).abs() <= (s as i32).abs() / 16 + 16, "{s} → {back}");
        }
        // Feste Werte aus G.711 – dieselben prüft die Web-App (brille-web/test.mjs)
        assert_eq!([lin2ulaw(0), lin2ulaw(1000), lin2ulaw(-1000), lin2ulaw(32767)], [0xff, 0xce, 0x4e, 0x80]);
    }

    #[test]
    fn wav_wird_klein_und_bleibt_sprache() {
        // 1 s Sinus 440 Hz bei 24 kHz (so liefert die Google-Stimme)
        let pcm: Vec<u8> =
            (0..24_000).flat_map(|i| ((f64::sin(i as f64 * 440.0 * std::f64::consts::TAU / 24_000.0) * 12_000.0) as i16).to_le_bytes()).collect();
        let wav = crate::voice::wav_from_pcm(&pcm, 24_000);
        let ulaw = ulaw_from_wav(&wav).unwrap();
        assert_eq!(ulaw.len(), 16_000);
        let back = wav_from_ulaw(&ulaw);
        let (p, rate) = pcm_from_wav(&back).unwrap();
        assert_eq!((p.len(), rate), (16_000, 16_000));
        // immer noch derselbe Ton: Nulldurchgänge zählen (440 Hz → etwa 880 je Sekunde)
        let kreuz = p.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((860..=900).contains(&kreuz), "{kreuz}");
        assert!(ulaw_from_wav(b"kein wav").is_none());
    }

    #[test]
    fn kamera_bitten() {
        for ja in ["Was siehst du?", "was ist das", "Schau mal, was steht da?", "Mach ein Foto", "Was halte ich in meiner Hand?", "Lies mir das vor"] {
            assert!(will_sehen(ja), "{ja}");
        }
        for nein in ["Wie wird das Wetter?", "Was ist das Wetter morgen", "Mach Musik an", "Wer ist das gewesen gestern im Stream"] {
            assert!(!will_sehen(nein), "{nein}");
        }
    }
}
