//! Nova hört den Ton des PCs (z.B. einen Discord-Call oder ein Video) direkt über Windows mit,
//! ohne Browser-Freigabe. Die eigentliche Aufnahme (WASAPI-Loopback) steckt in der App; hier liegen
//! Sprach-Erkennung in Stücken, WAV-Kodierung und das Werkzeug für Claude.

use crate::settings::Settings;
use crate::tools::{arg_i64, tool, Plugin, ToolError};
use crate::voice;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub const RATE: u32 = 16_000;
const FRAME: usize = 480; // 30 ms

/// Liefert den PC-Ton als Mono-Samples mit 16 kHz an `sink`, bis `sink` false zurückgibt.
/// Bei Stille ruft die Aufnahme `sink` regelmäßig mit einem leeren Stück auf.
pub trait AudioCapture: Send + Sync {
    fn capture(&self, sink: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String>;
}

pub fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect()
}

/// 16-bit-PCM-WAV, mono.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// Mischt Kanäle zu mono und rechnet auf 16 kHz um (lineare Interpolation; reicht für Sprache).
pub struct Resampler {
    channels: usize,
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: channels.max(1) as usize,
            step: rate as f64 / RATE as f64,
            pos: 0.0,
            last: 0.0,
        }
    }

    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        let mono: Vec<f32> = interleaved
            .chunks(self.channels)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect();
        while self.pos < mono.len() as f64 {
            let i = self.pos.floor() as usize;
            let frac = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.last } else { mono[i - 1] };
            let b = mono[i];
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= mono.len() as f64;
        if let Some(l) = mono.last() {
            self.last = *l;
        }
    }
}

/// Schneidet einen Tonstrom in Äußerungen: Sprache beginnt bei Lautstärke über der Schwelle und endet nach
/// kurzer Stille.
pub struct Segmenter {
    buf: Vec<f32>,
    pending: Vec<f32>,
    speech: Vec<f32>,
    in_speech: bool,
    silent_frames: usize,
    loud_frames: usize,
    pub threshold: f32,
}

const PREROLL_FRAMES: usize = 10; // 300 ms vor dem Sprechbeginn behalten
const END_SILENCE_FRAMES: usize = 30; // 900 ms Stille = Ende
const MIN_LOUD_FRAMES: usize = 8; // mindestens ~250 ms Sprache
const MAX_SAMPLES: usize = RATE as usize * 20;

impl Default for Segmenter {
    fn default() -> Self {
        Self {
            buf: vec![],
            pending: vec![],
            speech: vec![],
            in_speech: false,
            silent_frames: 0,
            loud_frames: 0,
            threshold: 0.012,
        }
    }
}

impl Segmenter {
    pub fn reset(&mut self) {
        self.pending.clear();
        self.speech.clear();
        self.in_speech = false;
        self.silent_frames = 0;
        self.loud_frames = 0;
    }

    /// Gibt fertige Äußerungen zurück.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        let mut done = vec![];
        self.pending.extend_from_slice(samples);
        // Stille ohne Daten (Loopback liefert dann nichts) beendet auch eine Äußerung
        if samples.is_empty() && self.in_speech {
            self.silent_frames += 4;
        }
        let mut start = 0;
        while self.pending.len() - start >= FRAME {
            let frame = &self.pending[start..start + FRAME];
            start += FRAME;
            let rms = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            let loud = rms > self.threshold;
            if self.in_speech {
                self.speech.extend_from_slice(frame);
                if loud {
                    self.silent_frames = 0;
                    self.loud_frames += 1;
                } else {
                    self.silent_frames += 1;
                }
            } else {
                self.buf.extend_from_slice(frame);
                let keep = PREROLL_FRAMES * FRAME;
                if self.buf.len() > keep {
                    self.buf.drain(..self.buf.len() - keep);
                }
                if loud {
                    self.in_speech = true;
                    self.loud_frames = 1;
                    self.silent_frames = 0;
                    self.speech = std::mem::take(&mut self.buf);
                }
            }
            if let Some(u) = self.finish_if_done() {
                done.push(u);
            }
        }
        self.pending.drain(..start);
        if let Some(u) = self.finish_if_done() {
            done.push(u);
        }
        done
    }

    fn finish_if_done(&mut self) -> Option<Vec<f32>> {
        if !self.in_speech
            || (self.silent_frames < END_SILENCE_FRAMES && self.speech.len() < MAX_SAMPLES)
        {
            return None;
        }
        let enough = self.loud_frames >= MIN_LOUD_FRAMES;
        let speech = std::mem::take(&mut self.speech);
        self.in_speech = false;
        self.silent_frames = 0;
        self.loud_frames = 0;
        enough.then_some(speech)
    }
}

pub type Heard = Arc<dyn Fn(String) + Send + Sync>;

pub struct HearingPlugin {
    pub capture: Arc<dyn AudioCapture>,
    pub settings: Arc<RwLock<Settings>>,
    /// Nova spricht oder denkt gerade -> nicht mithören (sonst hört er sich selbst)
    pub busy: Arc<AtomicBool>,
    /// Mithören läuft
    pub active: Arc<AtomicBool>,
    /// Bekommt jede verstandene Äußerung aus dem PC-Ton
    pub on_heard: Heard,
}

impl HearingPlugin {
    fn settings(&self) -> Settings {
        self.settings.read().map(|s| s.clone()).unwrap_or_default()
    }

    async fn record(&self, secs: u64) -> Result<Vec<f32>, ToolError> {
        let capture = self.capture.clone();
        tokio::task::spawn_blocking(move || {
            let mut all = Vec::new();
            let until = Instant::now() + Duration::from_secs(secs);
            capture.capture(&mut |s| {
                all.extend_from_slice(s);
                Instant::now() < until
            })?;
            Ok::<_, String>(all)
        })
        .await
        .map_err(|_| ToolError::new("Aufnahme abgestürzt"))?
        .map_err(ToolError::new)
    }

    fn start_listening(&self) {
        if self.active.swap(true, Ordering::SeqCst) {
            return;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<f32>>();
        let (capture, active, busy) =
            (self.capture.clone(), self.active.clone(), self.busy.clone());
        std::thread::spawn(move || {
            let mut seg = Segmenter::default();
            let result = capture.capture(&mut |s| {
                if busy.load(Ordering::SeqCst) {
                    seg.reset();
                } else {
                    for u in seg.push(s) {
                        let _ = tx.send(u);
                    }
                }
                active.load(Ordering::SeqCst)
            });
            if let Err(e) = result {
                log::error!("Mithören: {e}");
            }
            active.store(false, Ordering::SeqCst);
        });
        let (settings, on_heard) = (self.settings.clone(), self.on_heard.clone());
        tokio::spawn(async move {
            while let Some(utterance) = rx.recv().await {
                let s = settings.read().map(|s| s.clone()).unwrap_or_default();
                match voice::transcribe_any(&s, wav(&utterance), "audio/wav", Some(to_i16(&utterance))).await {
                    Ok(text) if !text.trim().is_empty() => on_heard(text.trim().to_string()),
                    Ok(_) => {}
                    Err(e) => log::warn!("Mithören, Spracherkennung: {e}"),
                }
            }
        });
    }
}

#[async_trait::async_trait]
impl Plugin for HearingPlugin {
    fn name(&self) -> &str {
        "pc_ton"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "pc_ton_anhoeren",
                "Hört für ein paar Sekunden den Ton des PCs mit (alles, was aus den Lautsprechern/dem Headset kommt: \
                 Discord-Call, Video, Musik) und gibt zurück, was gesprochen wurde.",
                json!({"sekunden": {"type": "integer", "description": "1 bis 60, Standard 10"}}),
                &[],
            ),
            tool(
                "mithoeren",
                "Schaltet dauerhaftes Mithören des PC-Tons an oder aus (z.B. während eines Discord-Calls). Was andere \
                 sagen, bekommst du dann laufend als Nachricht und kannst antworten, wenn es passt.",
                json!({"an": {"type": "boolean"}}),
                &["an"],
            ),
        ]
    }

    fn handle(&self, tool: &str, _: &Value) -> Result<String, ToolError> {
        Err(ToolError::new(format!("Unbekannt: {tool}")))
    }

    async fn handle_async(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        match tool {
            "pc_ton_anhoeren" => {
                let secs = arg_i64(args, "sekunden").unwrap_or(10).clamp(1, 60) as u64;
                let samples = self.record(secs).await?;
                let loud = samples.iter().any(|s| s.abs() > 0.01);
                if !loud {
                    return Ok("(Auf dem PC war nichts zu hören.)".into());
                }
                let text = voice::transcribe_any(&self.settings(), wav(&samples), "audio/wav", Some(to_i16(&samples)))
                    .await
                    .map_err(ToolError::from)?;
                Ok(if text.trim().is_empty() {
                    "(Ton, aber keine Sprache erkannt.)".into()
                } else {
                    format!("Gehört: {text}")
                })
            }
            "mithoeren" => {
                if args.get("an").and_then(Value::as_bool).unwrap_or(true) {
                    if self.settings().elevenlabs_api_key.is_empty() {
                        return Err(ToolError::new(
                            "Für die Spracherkennung fehlt der ElevenLabs-Schlüssel.",
                        ));
                    }
                    self.start_listening();
                    Ok("Ich höre jetzt den PC-Ton mit.".into())
                } else {
                    self.active.store(false, Ordering::SeqCst);
                    Ok("Mithören aus.".into())
                }
            }
            _ => self.handle(tool, args),
        }
    }

    fn context(&self) -> String {
        if self.active.load(Ordering::SeqCst) {
            "Du hörst gerade den PC-Ton mit.".into()
        } else {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, amp: f32) -> Vec<f32> {
        (0..n).map(|i| (i as f32 * 0.3).sin() * amp).collect()
    }

    #[test]
    fn segments_speech_between_silence() {
        let mut seg = Segmenter::default();
        let mut got = vec![];
        got.extend(seg.push(&tone(16_000, 0.0)));
        got.extend(seg.push(&tone(16_000, 0.3)));
        assert!(got.is_empty());
        got.extend(seg.push(&tone(16_000, 0.0)));
        assert_eq!(got.len(), 1);
        assert!(got[0].len() > 16_000 && got[0].len() < 40_000); // Sprache + Vorlauf + Stille am Ende
                                                                 // ein kurzes Knacken zählt nicht
        assert!(seg.push(&tone(960, 0.5)).is_empty());
        assert!(seg.push(&tone(32_000, 0.0)).is_empty());
        // leere Stücke (Loopback-Stille) beenden eine Äußerung auch
        seg.push(&tone(16_000, 0.3));
        let mut ended = vec![];
        for _ in 0..10 {
            ended.extend(seg.push(&[]));
        }
        assert_eq!(ended.len(), 1);
    }

    #[test]
    fn resamples_and_encodes() {
        let mut r = Resampler::new(48_000, 2);
        let mut out = vec![];
        r.process(&vec![0.5; 48_000 * 2], &mut out);
        assert!((out.len() as i64 - 16_000).abs() <= 1);
        let w = wav(&out);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + out.len() * 2);
    }
}
