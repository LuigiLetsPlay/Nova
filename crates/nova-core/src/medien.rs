//! Was läuft wirklich? Nova sagt bei Musik nur noch, was Windows gerade anzeigt (Titel und Künstler aus der
//! Mediensteuerung, ersatzweise der Fenstertitel von Spotify). Vorher drückte Nova irgendeinen „Play“-Knopf und
//! sagte „läuft“, ohne nachzusehen: Oft lief dann ein anderes Lied oder gar keins.
//!
//! Hier steht nur die Logik (auf jedem System prüfbar): Worte vergleichen, den richtigen Abspielknopf aussuchen und
//! den ehrlichen Bericht bauen. Das Auslesen selbst macht die Windows-App.

/// Das, was ein Programm gerade abspielt (oder zuletzt abgespielt hat).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Laeuft {
    /// Programm, z. B. „Spotify“
    pub app: String,
    pub titel: String,
    pub kuenstler: String,
    /// spielt wirklich (nicht pausiert)
    pub spielt: bool,
}

impl Laeuft {
    /// „Titel“ von Künstler
    pub fn satz(&self) -> String {
        let (t, k) = (self.titel.trim(), self.kuenstler.trim());
        if k.is_empty() {
            format!("„{t}“")
        } else {
            format!("„{t}“ von {k}")
        }
    }

    /// Dasselbe Stück (Groß/Klein egal)?
    pub fn gleich(&self, b: &Laeuft) -> bool {
        self.titel.trim().to_lowercase() == b.titel.trim().to_lowercase() && self.kuenstler.trim().to_lowercase() == b.kuenstler.trim().to_lowercase()
    }
}

/// Der Fenstertitel von Spotify: „Künstler - Titel“, solange etwas spielt; sonst nur „Spotify“, „Spotify Premium“ …
pub fn aus_fenstertitel(titel: &str) -> Option<Laeuft> {
    let t = titel.trim();
    if t.is_empty() || t.to_lowercase().starts_with("spotify") {
        return None;
    }
    let (kuenstler, titel) = match t.split_once(" - ") {
        Some((k, s)) => (k.trim().to_string(), s.trim().to_string()),
        None => (String::new(), t.to_string()),
    };
    Some(Laeuft { app: "Spotify".into(), titel, kuenstler, spielt: true })
}

/// Welcher Player zählt, wenn mehrere etwas melden: zuerst ein spielendes Spotify, dann irgendein spielender
/// (der „aktuelle“ von Windows steht vorne), dann ein pausiertes Spotify, dann der erste.
pub fn waehle(liste: Vec<Laeuft>) -> Option<Laeuft> {
    let spotify = |l: &&Laeuft| l.app == "Spotify";
    liste
        .iter()
        .find(|l| spotify(l) && l.spielt)
        .or_else(|| liste.iter().find(|l| l.spielt))
        .or_else(|| liste.iter().find(spotify))
        .or_else(|| liste.first())
        .cloned()
}

/// Füllwörter, die nichts über das Stück sagen.
const FUELL: [&str; 40] = [
    "von", "vom", "der", "die", "das", "den", "dem", "the", "ein", "eine", "einen", "song", "songs", "lied", "lieder", "playlist", "album", "musik",
    "auf", "in", "spotify", "bitte", "mal", "by", "feat", "ft", "und", "and", "mit", "mir", "was", "etwas", "irgendwas", "track", "titel", "stück",
    "stueck", "neue", "neues", "neuen",
];

/// Kleinbuchstaben, Umlaute und Akzente vereinfacht, nur Buchstaben und Ziffern.
fn glatt(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.to_lowercase().chars() {
        match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ç' => out.push('c'),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

fn alle_woerter(s: &str) -> Vec<String> {
    glatt(s).split_whitespace().map(String::from).collect()
}

/// Die Wörter, auf die es ankommt (ohne Füllwörter; einzelne Buchstaben zählen nicht, Ziffern schon).
fn woerter(s: &str) -> Vec<String> {
    alle_woerter(s).into_iter().filter(|w| !FUELL.contains(&w.as_str()) && (w.chars().count() >= 2 || w.chars().all(|c| c.is_ascii_digit()))).collect()
}

/// Kommt das Wort vor? Genau, oder als Anfang eines längeren Wortes („light“ in „lights“), ab vier Buchstaben.
fn kommt_vor(wort: &str, in_woertern: &[String]) -> bool {
    in_woertern.iter().any(|w| w == wort || (wort.chars().count() >= 4 && (w.starts_with(wort) || wort.starts_with(w.as_str()) && w.chars().count() >= 4)))
}

/// Welcher Anteil der Suchwörter steht im Text? 0.0 bis 1.0 (0, wenn die Suche nur aus Füllwörtern besteht).
pub fn deckung(suche: &str, text: &str) -> f32 {
    let such = woerter(suche);
    if such.is_empty() {
        return 0.0;
    }
    let hat = alle_woerter(text);
    such.iter().filter(|w| kommt_vor(w, &hat)).count() as f32 / such.len() as f32
}

/// Passt das, was läuft, zu seinem Wunsch? (mindestens die Hälfte seiner Wörter steht in Titel oder Künstler)
pub fn passt(suche: &str, l: &Laeuft) -> bool {
    deckung(suche, &format!("{} {}", l.titel, l.kuenstler)) >= 0.5
}

/// Ist das ein Knopf, der etwas abspielt? („Play X by Y“, „X von Y abspielen“ – nicht „Playlist erstellen“)
fn spielt_ab(beschriftung: &str) -> bool {
    let w = alle_woerter(beschriftung);
    const JA: [&str; 7] = ["play", "abspielen", "wiedergeben", "wiedergabe", "spielen", "starten", "hore"];
    const NEIN: [&str; 22] = [
        "pause", "pausieren", "erstellen", "create", "hinzufugen", "add", "entfernen", "remove", "optionen", "options", "mehr", "more", "folgen", "follow",
        "teilen", "share", "download", "herunterladen", "speichern", "save", "zufallige", "shuffle",
    ];
    w.iter().any(|x| JA.contains(&x.as_str())) && !w.iter().any(|x| NEIN.contains(&x.as_str()))
}

/// Die Beschriftungen, die nach einem Abspielknopf aussehen (fürs Protokoll, wenn keiner zum Wunsch passt).
pub fn abspielknoepfe(knoepfe: &[String]) -> Vec<String> {
    knoepfe.iter().filter(|k| spielt_ab(k)).cloned().collect()
}

/// Sucht unter den Knöpfen eines Musikprogramms den Abspielknopf, der am besten zum Wunsch passt. Ein nackter
/// „Play“-Knopf zählt nicht: Der gehört oft zur Leiste unten oder zu irgendeiner Playlist am Rand, und genau so lief
/// früher das falsche Lied. None = kein Knopf, der sicher zum Wunsch gehört.
pub fn bester_knopf(suche: &str, knoepfe: &[String]) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, k) in knoepfe.iter().enumerate() {
        if !spielt_ab(k) {
            continue;
        }
        let d = deckung(suche, k);
        if d >= 0.5 && best.is_none_or(|(_, b)| d > b) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// Was nach einem Startversuch herauskam.
#[derive(Debug, Clone, PartialEq)]
pub struct Bericht {
    /// Es läuft etwas Neues oder das Gewünschte
    pub ok: bool,
    /// Nova hat nachgesehen, was läuft (sonst nur gedrückt)
    pub geprueft: bool,
    /// Für das Modell: was wirklich ist und wie es weitergeht
    pub text: String,
    /// Ein kurzer wahrer Satz, den Nova so sagen kann
    pub sagen: String,
}

const WEITER: &str = "Behaupte NICHT, dass es läuft. Mit Händen (pc_-Werkzeuge): Spotify zeigt die Suche schon – schau mit pc_schauen hin, \
doppelklick auf die Zeile des passenden Treffers und prüf danach mit musik_laeuft. Ohne Hände: desktop_sehen/desktop_bedienen (--app Spotify), \
danach musik_laeuft. Klappt es nicht, sag ihm ehrlich, dass das Lied nicht gestartet ist.";

/// Baut den ehrlichen Bericht: `vorher`/`nachher` = was vor und nach dem Versuch lief (Err = nicht lesbar),
/// `gedrueckt` = Beschriftung des Knopfes, den Nova gedrückt hat.
pub fn bericht(suche: &str, vorher: Option<&Laeuft>, nachher: &Result<Option<Laeuft>, String>, gedrueckt: Option<&str>) -> Bericht {
    match nachher {
        Ok(Some(l)) if l.spielt && passt(suche, l) => Bericht {
            ok: true,
            geprueft: true,
            text: format!("GEPRÜFT: In {} läuft jetzt {}. Sag ihm genau das in einem kurzen Satz.", app(l), l.satz()),
            sagen: format!("Läuft: {}.", ohne_zeichen(l)),
        },
        // Nova hat gedrückt und es läuft etwas anderes als vorher: Das ist neu gestartet (bei Playlists und Alben passt
        // der Titel nie zum Wunsch). Ohne Druck ist ein neues Lied nur Zufall (das alte war gerade zu Ende) – kein Erfolg.
        Ok(Some(l)) if l.spielt && gedrueckt.is_some() && vorher.is_none_or(|v| !v.gleich(l)) => Bericht {
            ok: true,
            geprueft: true,
            text: format!(
                "GEPRÜFT: Nach der Suche „{suche}“ läuft in {} jetzt {}. Sag ihm genau diesen Titel. Wollte er ein bestimmtes Lied und das ist es \
                 nicht, sag ehrlich, was stattdessen läuft, und starte das richtige (die Suche ist in Spotify offen).",
                app(l),
                l.satz()
            ),
            sagen: format!("Jetzt läuft {}.", ohne_zeichen(l)),
        },
        Ok(Some(l)) if l.spielt => {
            // „weiter“ nur, wenn es wirklich dasselbe Stück wie vorher ist
            let weiter = if vorher.is_some_and(|v| v.gleich(l)) { "weiter " } else { "" };
            Bericht {
                ok: false,
                geprueft: true,
                text: format!("NICHT GESTARTET (geprüft): Es läuft {weiter}{}, nicht „{suche}“. {WEITER}", l.satz()),
                sagen: format!("Das hat nicht geklappt: Es läuft {weiter}{}.", ohne_zeichen(l)),
            }
        }
        Ok(Some(l)) => Bericht {
            ok: false,
            geprueft: true,
            text: format!("NICHT GESTARTET (geprüft): {} ist pausiert (zuletzt {}), „{suche}“ läuft nicht. {WEITER}", app(l), l.satz()),
            sagen: format!("Das hat nicht geklappt: {} ist pausiert, {suche} läuft nicht.", app(l)),
        },
        Ok(None) => Bericht {
            ok: false,
            geprueft: true,
            text: format!("NICHT GESTARTET (geprüft): Es läuft gerade nichts, auch nicht „{suche}“. {WEITER}"),
            sagen: format!("Das hat nicht geklappt: Spotify zeigt die Suche nach {suche}, aber es läuft nichts."),
        },
        Err(grund) => match gedrueckt {
            Some(knopf) => Bericht {
                ok: true,
                geprueft: false,
                text: format!(
                    "NICHT GEPRÜFT: Ich habe in Spotify „{knopf}“ gedrückt, kann hier aber nicht auslesen, was läuft ({grund}). Sag ihm ehrlich: \
                     gestartet, aber nicht nachgeprüft. Mit Händen: schau mit pc_schauen nach, bevor du mehr behauptest."
                ),
                sagen: format!("Ich habe {suche} in Spotify gestartet, konnte aber nicht prüfen, ob es wirklich läuft."),
            },
            None => Bericht {
                ok: false,
                geprueft: false,
                text: format!("NICHT GESTARTET: Spotify zeigt die Suche „{suche}“, aber ich konnte nichts starten und nicht auslesen, was läuft ({grund}). {WEITER}"),
                sagen: format!("Spotify zeigt die Suche nach {suche}, aber ich konnte das Lied nicht starten."),
            },
        },
    }
}

/// Die Antwort auf „was läuft gerade?“ – nur, was wirklich ausgelesen wurde.
pub fn stand_text(stand: &Result<Option<Laeuft>, String>) -> String {
    match stand {
        Ok(Some(l)) if l.spielt => format!("GEPRÜFT: In {} läuft gerade {}.", app(l), l.satz()),
        Ok(Some(l)) => format!("GEPRÜFT: Gerade läuft nichts. {} ist pausiert, zuletzt lief {}.", app(l), l.satz()),
        Ok(None) => "GEPRÜFT: Gerade läuft nichts (kein Programm meldet Musik oder Video).".to_string(),
        Err(e) => format!("Ich kann hier nicht auslesen, was läuft ({e}). Sag das ehrlich, oder schau mit pc_schauen auf den Bildschirm."),
    }
}

fn app(l: &Laeuft) -> &str {
    if l.app.trim().is_empty() {
        "dem Player"
    } else {
        l.app.trim()
    }
}

/// „Titel von Künstler“ ohne Anführungszeichen (zum Vorlesen)
fn ohne_zeichen(l: &Laeuft) -> String {
    let (t, k) = (l.titel.trim(), l.kuenstler.trim());
    if k.is_empty() {
        t.to_string()
    } else {
        format!("{t} von {k}")
    }
}

/// Macht aus der Kennung eines Programms in der Mediensteuerung einen lesbaren Namen
/// („SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify“ oder „Spotify.exe“ → „Spotify“).
pub fn app_name(kennung: &str) -> String {
    let k = kennung.trim();
    let l = k.to_lowercase();
    for (teil, name) in [("spotify", "Spotify"), ("chrome", "Chrome"), ("msedge", "Edge"), ("firefox", "Firefox"), ("opera", "Opera"), ("brave", "Brave"), ("vlc", "VLC"), ("zunemusic", "Medienwiedergabe"), ("itunes", "iTunes"), ("applemusic", "Apple Music"), ("tidal", "Tidal"), ("deezer", "Deezer"), ("amazon", "Amazon Music"), ("youtube", "YouTube")] {
        if l.contains(teil) {
            return name.to_string();
        }
    }
    let kurz = k.rsplit('!').next().unwrap_or(k);
    kurz.trim_end_matches(".exe").trim_end_matches(".EXE").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(titel: &str, kuenstler: &str, spielt: bool) -> Laeuft {
        Laeuft { app: "Spotify".into(), titel: titel.into(), kuenstler: kuenstler.into(), spielt }
    }

    #[test]
    fn fenstertitel_von_spotify() {
        assert_eq!(aus_fenstertitel("The Weeknd - Blinding Lights"), Some(l("Blinding Lights", "The Weeknd", true)));
        assert_eq!(aus_fenstertitel("Spotify Premium"), None);
        assert_eq!(aus_fenstertitel("Spotify"), None);
        assert_eq!(aus_fenstertitel("  "), None);
        assert_eq!(aus_fenstertitel("Ohne Strich").unwrap().titel, "Ohne Strich");
        // Nur der erste Strich trennt: der Titel darf selbst einen haben
        assert_eq!(aus_fenstertitel("Drake - One Dance - Remix").unwrap().titel, "One Dance - Remix");
    }

    #[test]
    fn wunsch_und_wirklichkeit() {
        let bl = l("Blinding Lights", "The Weeknd", true);
        assert!(passt("Blinding Lights", &bl));
        assert!(passt("blinding light von the weeknd", &bl), "Hörfehler am Wortende und Füllwörter");
        assert!(passt("The Weeknd", &bl));
        assert!(passt("spiel was von Weeknd auf Spotify", &bl));
        assert!(!passt("Drake", &bl));
        assert!(!passt("GTA 6 Playlist", &bl));
        assert!(!passt("Playlist", &bl), "nur Füllwörter passen nie");
        assert!(passt("Für Elise", &l("Für Elise", "Beethoven", true)));
        assert!(passt("fuer elise", &l("Für Elise", "Beethoven", true)) || passt("für elise", &l("Fur Elise", "Beethoven", true)));
        assert!(passt("99 Luftballons", &l("99 Luftballons", "Nena", true)), "Zahlen zählen mit");
    }

    #[test]
    fn nur_der_passende_abspielknopf() {
        let k: Vec<String> = [
            "Play Liked Songs",                          // Leiste am Rand: gehört nicht zum Wunsch
            "Play",                                       // nackt: Leiste unten oder Top-Ergebnis, unsicher
            "More options for Blinding Lights by The Weeknd",
            "Play Blinding Lights by The Weeknd",
            "Save to Your Library",
            "Pause",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(bester_knopf("Blinding Lights", &k), Some(3));
        assert_eq!(bester_knopf("The Weeknd", &k), Some(3));
        assert_eq!(bester_knopf("Drake", &k), None, "lieber keinen Knopf als den falschen");
        assert_eq!(bester_knopf("spiel Musik", &k), None, "ohne echte Wörter wird nichts gedrückt");
        let de: Vec<String> = ["Playlist erstellen", "GTA 6 Playlist abspielen", "Blinding Lights von The Weeknd abspielen", "Weitere Optionen für GTA 6"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(bester_knopf("GTA 6 Playlist", &de), Some(1));
        assert_eq!(bester_knopf("blinding lights", &de), Some(2));
        // Der Knopf mit der besseren Deckung gewinnt, nicht der erste
        let zwei: Vec<String> = ["Play One Dance by Drake", "Play God's Plan by Drake"].iter().map(|s| s.to_string()).collect();
        assert_eq!(bester_knopf("Drake Gods Plan", &zwei), Some(1));
    }

    #[test]
    fn bericht_sagt_nur_geprueftes() {
        let alt = l("Alter Song", "Irgendwer", true);
        let neu = l("Blinding Lights", "The Weeknd", true);
        // Das Gewünschte läuft
        let b = bericht("Blinding Lights", Some(&alt), &Ok(Some(neu.clone())), Some("Play Blinding Lights by The Weeknd"));
        assert!(b.ok && b.geprueft);
        assert_eq!(b.sagen, "Läuft: Blinding Lights von The Weeknd.");
        assert!(b.text.starts_with("GEPRÜFT"));
        // Es läuft einfach das Alte weiter: niemals „läuft“ sagen
        let b = bericht("Blinding Lights", Some(&alt), &Ok(Some(alt.clone())), Some("Play"));
        assert!(!b.ok && b.geprueft);
        assert!(b.text.starts_with("NICHT GESTARTET") && b.text.contains("Alter Song") && b.text.contains("musik_laeuft"));
        assert!(b.sagen.contains("nicht geklappt"));
        // Eine Playlist: der Titel passt nicht zum Wunsch, aber es läuft etwas Neues – dann genau das sagen
        let jungle = l("Welcome to the Jungle", "Guns N' Roses", true);
        let b = bericht("GTA 6 Playlist", Some(&alt), &Ok(Some(jungle.clone())), Some("GTA 6 Playlist abspielen"));
        assert!(b.ok && b.geprueft);
        assert_eq!(b.sagen, "Jetzt läuft Welcome to the Jungle von Guns N' Roses.");
        // Vorher lief nichts, jetzt etwas Neues
        assert!(bericht("Lofi", None, &Ok(Some(l("Chill Beat", "", true))), Some("Lofi Beats abspielen")).ok);
        // Nichts gedrückt, und zufällig hat gerade das nächste Lied angefangen: Das hat Nova nicht gestartet
        let b = bericht("GTA 6 Playlist", Some(&alt), &Ok(Some(jungle.clone())), None);
        assert!(!b.ok && b.geprueft && b.text.starts_with("NICHT GESTARTET"));
        assert_eq!(b.sagen, "Das hat nicht geklappt: Es läuft Welcome to the Jungle von Guns N' Roses.");
        // Vorher pausiert, jetzt läuft nur dasselbe alte Stück wieder (so lief früher „irgendein anderer Song“): kein Erfolg
        let pausiert = l("Alter Song", "Irgendwer", false);
        let b = bericht("Drake", Some(&pausiert), &Ok(Some(alt.clone())), Some("Play"));
        assert!(!b.ok && b.text.contains("Es läuft weiter „Alter Song“"));
        // Pausiert oder gar nichts
        assert!(!bericht("Drake", Some(&alt), &Ok(Some(pausiert.clone())), Some("x")).ok);
        assert!(bericht("Drake", None, &Ok(None), Some("x")).text.contains("läuft gerade nichts"));
        // Nicht lesbar: gedrückt → ehrlich „nicht geprüft“; nichts gedrückt → nicht gestartet
        let b = bericht("Drake", None, &Err("keine Mediensteuerung".into()), Some("Play Drake"));
        assert!(b.ok && !b.geprueft && b.text.starts_with("NICHT GEPRÜFT") && b.sagen.contains("nicht prüfen"));
        let b = bericht("Drake", None, &Err("keine Mediensteuerung".into()), None);
        assert!(!b.ok && !b.geprueft);
        // Er wünscht sich das Lied, das schon läuft
        assert!(bericht("Alter Song", Some(&alt), &Ok(Some(alt.clone())), None).ok);
    }

    #[test]
    fn welcher_player_zaehlt() {
        let yt = Laeuft { app: "Chrome".into(), titel: "Video".into(), kuenstler: String::new(), spielt: true };
        let sp = l("Lied", "Band", true);
        let sp_pause = l("Lied", "Band", false);
        assert_eq!(waehle(vec![yt.clone(), sp.clone()]), Some(sp.clone()), "spielendes Spotify zuerst");
        assert_eq!(waehle(vec![sp_pause.clone(), yt.clone()]), Some(yt.clone()), "was wirklich spielt, schlägt ein pausiertes Spotify");
        assert_eq!(waehle(vec![Laeuft { spielt: false, ..yt.clone() }, sp_pause.clone()]), Some(sp_pause));
        assert_eq!(waehle(vec![]), None);
    }

    #[test]
    fn stand_und_namen() {
        assert!(stand_text(&Ok(Some(l("A", "B", true)))).contains("läuft gerade „A“ von B"));
        assert!(stand_text(&Ok(Some(l("A", "B", false)))).contains("pausiert"));
        assert!(stand_text(&Ok(None)).contains("läuft nichts"));
        assert!(stand_text(&Err("x".into())).contains("nicht auslesen"));
        assert_eq!(app_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), "Spotify");
        assert_eq!(app_name("Spotify.exe"), "Spotify");
        assert_eq!(app_name("chrome.exe"), "Chrome");
        assert_eq!(app_name("Foo.Bar_123!App"), "App");
    }
}
