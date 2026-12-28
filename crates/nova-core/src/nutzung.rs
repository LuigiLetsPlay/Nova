//! Verbrauchszähler: wie oft und wie viel Nova welche KI benutzt hat (heute, diesen Monat, insgesamt).
//!
//! Gezählt wird nur, was wirklich durchlief. Die Zahlen liegen in `nutzung.json` im Datenordner – dieselbe Datei
//! und dasselbe Format wie in früheren Versionen, damit seine bisherigen Zähler weiterlaufen.

use chrono::{Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const CLAUDE: &str = "Claude-Abo";
pub const CHATGPT: &str = "ChatGPT-Abo";
pub const FREI: &str = "Freie KIs";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Konto {
    pub tag: String,
    pub anfragen_heute: u64,
    pub tokens_heute: u64,
    pub monat: String,
    pub anfragen_monat: u64,
    pub tokens_monat: u64,
    pub anfragen_gesamt: u64,
    pub tokens_gesamt: u64,
    /// Was dieselbe Menge über die bezahlte API diesen Monat gekostet hätte (nur zur Einordnung)
    pub wert_usd_monat: f64,
    pub zuletzt: String,
    pub limit_zuletzt: String,
}

impl Konto {
    /// Neuer Tag oder Monat: die jeweiligen Zähler beginnen bei null.
    fn rollen(&mut self, now: NaiveDateTime) {
        let (tag, monat) = (now.format("%Y-%m-%d").to_string(), now.format("%Y-%m").to_string());
        if self.tag != tag {
            self.tag = tag;
            self.anfragen_heute = 0;
            self.tokens_heute = 0;
        }
        if self.monat != monat {
            self.monat = monat;
            self.anfragen_monat = 0;
            self.tokens_monat = 0;
            self.wert_usd_monat = 0.0;
        }
    }

    fn zaehlen(&mut self, now: NaiveDateTime, tokens: u64, wert_usd: f64) {
        self.rollen(now);
        self.anfragen_heute += 1;
        self.anfragen_monat += 1;
        self.anfragen_gesamt += 1;
        self.tokens_heute += tokens;
        self.tokens_monat += tokens;
        self.tokens_gesamt += tokens;
        self.wert_usd_monat += wert_usd;
        self.zuletzt = now.format("%d.%m.%Y, %H:%M").to_string();
    }
}

pub type Konten = BTreeMap<String, Konto>;

static PFAD: OnceLock<PathBuf> = OnceLock::new();
static SPERRE: Mutex<()> = Mutex::new(());

/// Beim Start: wo die Datei liegt.
pub fn set_dir(data_dir: &std::path::Path) {
    let _ = PFAD.set(data_dir.join("nutzung.json"));
}

fn lesen() -> Konten {
    PFAD.get()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn schreiben(k: &Konten) {
    if let Some(p) = PFAD.get() {
        let _ = std::fs::write(p, serde_json::to_string_pretty(k).unwrap_or_default());
    }
}

/// Grobe Token-Schätzung aus Textlängen (Abos melden keine genauen Zahlen).
pub fn schaetzen(zeichen: usize) -> u64 {
    (zeichen as u64).div_ceil(4)
}

/// Was `tokens` bei Claude über die bezahlte API ungefähr gekostet hätten (gemischt Ein-/Ausgabe, Opus-Klasse).
pub fn claude_wert_usd(tokens: u64) -> f64 {
    tokens as f64 / 1_000_000.0 * 8.0
}

/// Eine Anfrage ist durchgelaufen.
pub fn zaehlen(konto: &str, tokens: u64, wert_usd: f64) {
    let _g = SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = lesen();
    k.entry(konto.to_string()).or_default().zaehlen(Local::now().naive_local(), tokens, wert_usd);
    schreiben(&k);
}

/// Das Konto ist ins Limit gelaufen.
pub fn limit(konto: &str) {
    let _g = SPERRE.lock().unwrap_or_else(|e| e.into_inner());
    let mut k = lesen();
    k.entry(konto.to_string()).or_default().limit_zuletzt = Local::now().format("%d.%m.%Y, %H:%M").to_string();
    schreiben(&k);
}

/// Alle Konten mit aktuellen Tages-/Monatszahlen.
pub fn alle() -> Konten {
    let now = Local::now().naive_local();
    let mut k = lesen();
    for v in k.values_mut() {
        v.rollen(now);
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn t(d: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, m, d).unwrap().and_hms_opt(12, 0, 0).unwrap()
    }

    #[test]
    fn tag_und_monat_rollen() {
        let mut k = Konto::default();
        k.zaehlen(t(30, 11), 100, 0.5);
        k.zaehlen(t(30, 11), 50, 0.5);
        assert_eq!((k.anfragen_heute, k.tokens_heute, k.anfragen_monat), (2, 150, 2));
        k.zaehlen(t(1, 12), 10, 0.1);
        assert_eq!((k.anfragen_heute, k.anfragen_monat, k.anfragen_gesamt, k.tokens_gesamt), (1, 1, 3, 160));
        assert!((k.wert_usd_monat - 0.1).abs() < 1e-9);
        assert_eq!(k.zuletzt, "01.12.2026, 12:00");
    }

    #[test]
    fn altes_format_wird_gelesen() {
        let alt = r#"{"Claude-Abo":{"tag":"2026-11-19","anfragen_heute":3,"tokens_heute":9000,"monat":"2026-11","anfragen_monat":40,"tokens_monat":120000,"anfragen_gesamt":41,"tokens_gesamt":123000,"wert_usd_monat":1.5,"zuletzt":"19.11.2026, 21:40","limit_zuletzt":""}}"#;
        let k: Konten = serde_json::from_str(alt).unwrap();
        assert_eq!(k[CLAUDE].anfragen_gesamt, 41);
        assert_eq!(schaetzen(9), 3);
    }
}
