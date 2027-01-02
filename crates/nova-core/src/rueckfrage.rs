//! Fragt ein Programm beim Schließen nach („Möchten Sie die Änderungen speichern?“)?
//!
//! Vorher bat Nova das Fenster nur zu schließen, wartete einen Augenblick und gab auf: Paint blieb mit seiner
//! Rückfrage offen stehen. Jetzt erkennt Nova die Rückfrage an ihren Knöpfen und drückt den, den er will – aber nur,
//! wenn er es gesagt hat. Ungespeichertes wirft Nova nie von sich aus weg.

/// Was er zum Speichern gesagt hat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wahl {
    /// nichts dazu gesagt: Nova fragt
    Fragen,
    Verwerfen,
    Sichern,
    /// doch nicht schließen
    Abbrechen,
}

impl Wahl {
    /// Aus der Aktion eines Fenster-Befehls („schliessen_verwerfen“ …).
    pub fn aus_aktion(aktion: &str) -> Option<Wahl> {
        match aktion {
            "schliessen" => Some(Wahl::Fragen),
            "schliessen_verwerfen" => Some(Wahl::Verwerfen),
            "schliessen_speichern" => Some(Wahl::Sichern),
            "schliessen_abbrechen" => Some(Wahl::Abbrechen),
            _ => None,
        }
    }

    /// Aus dem, was das Modell bei `speichern` angibt (ja/nein/abbrechen, auch als Wahrheitswert).
    pub fn aus_angabe(v: Option<&serde_json::Value>) -> Wahl {
        let t = match v {
            Some(serde_json::Value::Bool(true)) => "ja".to_string(),
            Some(serde_json::Value::Bool(false)) => "nein".to_string(),
            Some(serde_json::Value::String(s)) => s.trim().to_lowercase(),
            _ => String::new(),
        };
        match t.as_str() {
            "nein" | "nicht" | "verwerfen" | "nicht speichern" | "ohne speichern" | "false" | "no" => Wahl::Verwerfen,
            "ja" | "speichern" | "sichern" | "true" | "yes" => Wahl::Sichern,
            "abbrechen" | "offen lassen" | "cancel" => Wahl::Abbrechen,
            _ => Wahl::Fragen,
        }
    }

    pub fn aktion(self) -> &'static str {
        match self {
            Wahl::Fragen => "schliessen",
            Wahl::Verwerfen => "schliessen_verwerfen",
            Wahl::Sichern => "schliessen_speichern",
            Wahl::Abbrechen => "schliessen_abbrechen",
        }
    }
}

/// Die Knöpfe einer Speichern-Rückfrage (Stellen in der Liste der Beschriftungen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frage {
    pub verwerfen: usize,
    pub sichern: Option<usize>,
    pub abbrechen: Option<usize>,
}

impl Frage {
    /// Der Knopf zu seiner Wahl.
    pub fn knopf(&self, wahl: Wahl) -> Option<usize> {
        match wahl {
            Wahl::Verwerfen => Some(self.verwerfen),
            Wahl::Sichern => self.sichern,
            Wahl::Abbrechen => self.abbrechen,
            Wahl::Fragen => None,
        }
    }
}

const VERWERFEN: [&str; 12] = [
    "nicht speichern", "dont save", "verwerfen", "discard", "anderungen verwerfen", "discard changes", "nicht sichern", "ohne speichern schliessen",
    "schliessen ohne speichern", "close without saving", "ohne speichern beenden", "nein nicht speichern",
];
const SICHERN: [&str; 6] = ["speichern", "save", "sichern", "alle speichern", "save all", "ja speichern"];
const ABBRECHEN: [&str; 2] = ["abbrechen", "cancel"];

/// Beschriftung vergleichbar machen: klein, ohne „&“-Kürzel, Apostrophe, Satzzeichen und Tastenhinweise wie „(N)“.
fn glatt(s: &str) -> String {
    let ohne_hinweis = match s.rfind('(') {
        Some(i) if s[i..].chars().count() <= 4 && s.trim_end().ends_with(')') => &s[..i],
        _ => s,
    };
    let mut out = String::new();
    for c in ohne_hinweis.to_lowercase().chars() {
        match c {
            'ä' => out.push('a'),
            'ö' => out.push('o'),
            'ü' => out.push('u'),
            'ß' => out.push_str("ss"),
            '&' | '\'' | '’' | '`' | '´' => {}
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Steht in diesen Knöpfen eine Speichern-Rückfrage? Nur wenn es einen eindeutigen „Nicht speichern“-Knopf gibt
/// (ein bloßes „Nein“ zählt nicht: Bei „Wirklich beenden? Ja/Nein“ hieße es das Gegenteil).
///
/// „Speichern“ und „Abbrechen“ gibt es oft noch einmal in der Leiste des Fensters (Paint hat oben einen eigenen
/// Speichern-Knopf). Gemeint sind die der Rückfrage: Sie stehen direkt neben „Nicht speichern“. Ein gleichnamiger
/// Knopf weiter weg zählt nicht.
pub fn finden(knoepfe: &[String]) -> Option<Frage> {
    let g: Vec<String> = knoepfe.iter().map(|k| glatt(k)).collect();
    let verwerfen = g.iter().position(|k| VERWERFEN.contains(&k.as_str()))?;
    let daneben = |liste: &[&str]| {
        g.iter()
            .enumerate()
            .filter(|(i, k)| liste.contains(&k.as_str()) && i.abs_diff(verwerfen) <= NAH)
            .min_by_key(|(i, _)| i.abs_diff(verwerfen))
            .map(|(i, _)| i)
    };
    Some(Frage { verwerfen, sichern: daneben(&SICHERN), abbrechen: daneben(&ABBRECHEN) })
}

/// So weit dürfen die Knöpfe einer Rückfrage in der Liste auseinanderstehen (dazwischen liegt höchstens ein „Schließen“).
const NAH: usize = 3;

#[cfg(test)]
mod tests {
    use super::*;

    fn k(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn erkennt_die_rueckfrage() {
        // Paint und der Editor auf Deutsch, mitten unter den anderen Knöpfen des Fensters
        let paint = k(&["Datei", "Rückgängig", "Pinsel", "Speichern", "Nicht speichern", "Abbrechen", "Schließen"]);
        assert_eq!(finden(&paint), Some(Frage { verwerfen: 4, sichern: Some(3), abbrechen: Some(5) }));
        // Englisch, mit Tastenkürzeln und typografischem Apostroph
        let en = k(&["&Save", "Do&n’t Save", "Cancel"]);
        assert_eq!(finden(&en), Some(Frage { verwerfen: 1, sichern: Some(0), abbrechen: Some(2) }));
        assert!(finden(&k(&["Speichern (S)", "Nicht speichern (N)", "Abbrechen"])).is_some());
        assert_eq!(finden(&k(&["Verwerfen", "Abbrechen"])).unwrap().sichern, None);
        // Keine Rückfrage: ein normales Fenster mit „Speichern“ in der Leiste, oder eine Ja/Nein-Frage
        assert_eq!(finden(&k(&["Speichern", "Öffnen", "Drucken"])), None);
        assert_eq!(finden(&k(&["Ja", "Nein"])), None, "„Nein“ allein heißt nicht „nicht speichern“");
        assert_eq!(finden(&[]), None);
        // Paint hat oben in der Leiste einen eigenen Speichern-Knopf: gemeint ist der neben „Nicht speichern“
        let leiste = k(&["Speichern", "Datei", "Rückgängig", "Wiederholen", "Pinsel", "Abbrechen", "Farbe 1", "Farbe 2", "Zoom", "Speichern", "Nicht speichern", "Abbrechen"]);
        assert_eq!(finden(&leiste), Some(Frage { verwerfen: 10, sichern: Some(9), abbrechen: Some(11) }));
        // Die Rückfrage hat gar kein „Speichern“: dann nicht den Knopf aus der Leiste nehmen
        let ohne = k(&["Speichern", "Datei", "Rückgängig", "Wiederholen", "Pinsel", "Zoom", "Verwerfen", "Abbrechen"]);
        assert_eq!(finden(&ohne), Some(Frage { verwerfen: 6, sichern: None, abbrechen: Some(7) }));
    }

    #[test]
    fn seine_wahl() {
        let f = Frage { verwerfen: 4, sichern: Some(3), abbrechen: None };
        assert_eq!(f.knopf(Wahl::Verwerfen), Some(4));
        assert_eq!(f.knopf(Wahl::Sichern), Some(3));
        assert_eq!(f.knopf(Wahl::Abbrechen), None);
        assert_eq!(f.knopf(Wahl::Fragen), None, "ohne seine Ansage drückt Nova nichts");
        for w in [Wahl::Fragen, Wahl::Verwerfen, Wahl::Sichern, Wahl::Abbrechen] {
            assert_eq!(Wahl::aus_aktion(w.aktion()), Some(w));
        }
        assert_eq!(Wahl::aus_aktion("minimieren"), None);
        assert_eq!(Wahl::aus_angabe(Some(&serde_json::json!("nein"))), Wahl::Verwerfen);
        assert_eq!(Wahl::aus_angabe(Some(&serde_json::json!(false))), Wahl::Verwerfen);
        assert_eq!(Wahl::aus_angabe(Some(&serde_json::json!("Ja"))), Wahl::Sichern);
        assert_eq!(Wahl::aus_angabe(Some(&serde_json::json!("abbrechen"))), Wahl::Abbrechen);
        assert_eq!(Wahl::aus_angabe(None), Wahl::Fragen);
        assert_eq!(Wahl::aus_angabe(Some(&serde_json::json!("vielleicht"))), Wahl::Fragen);
    }
}
