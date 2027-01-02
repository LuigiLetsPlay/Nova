//! Nachprüfen: Nova sagt nur „erledigt“, wenn sie nachgesehen hat, dass es wirklich stimmt.
//!
//! Früher meldeten viele Werkzeuge schon Erfolg, sobald der Befehl abgeschickt war („Steam ist offen.“, obwohl nur
//! der Start angestoßen war). Jetzt schaut Nova nach jeder Aktion kurz selbst nach – billig und schnell, ohne
//! zweite KI-Runde – und schreibt das Urteil an den Anfang des Ergebnisses:
//!
//! - `GEPRÜFT:` nachgesehen, es stimmt (Fenster ist da, Eintrag steht in der Liste, Dienst hat bestätigt …)
//! - `NICHT GEPRÜFT:` ausgeführt, aber Nova konnte es nicht nachsehen (z. B. ans Handy übergeben)
//! - `NICHT GESCHAFFT:` nachgesehen, es hat NICHT geklappt – oder das Werkzeug meldete einen Fehler
//!
//! Die KI darf „erledigt“ nur bei `GEPRÜFT` sagen (steht im Systemprompt), und `gegencheck` fängt am Ende eines
//! Auftrags eine Antwort ab, die trotzdem Erfolg behauptet.
//!
//! Was „nachsehen“ heißt, hängt vom Werkzeug ab (`art`). Die Augen am PC (offene Fenster) liefert die Windows-App
//! über `augen_setzen`; ohne Augen (Tests, Handy) wird ehrlich `NICHT GEPRÜFT` gemeldet.

use crate::tools::Registry;
use serde_json::{json, Value};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub const GEPRUEFT: &str = "GEPRÜFT";
pub const NICHT_GEPRUEFT: &str = "NICHT GEPRÜFT";
pub const NICHT_GESCHAFFT: &str = "NICHT GESCHAFFT";

/// Ein offenes Fenster, so wie Windows es meldet.
#[derive(Debug, Clone, PartialEq)]
pub struct Fenster {
    pub id: isize,
    /// Programm (z. B. „chrome“, „Spotify“)
    pub app: String,
    pub titel: String,
    pub vorne: bool,
}

/// Womit Nova am PC nachsieht. Nur lesen, nie etwas verändern.
pub trait Augen: Send + Sync {
    /// Alle sichtbaren Fenster (ohne Nova selbst). None = gerade nicht lesbar.
    fn fenster(&self) -> Option<Vec<Fenster>>;
}

static AUGEN: RwLock<Option<Arc<dyn Augen>>> = RwLock::new(None);

/// Die Windows-App setzt hier ihre Augen ein (einmal beim Start).
pub fn augen_setzen(a: Arc<dyn Augen>) {
    *AUGEN.write().unwrap_or_else(|e| e.into_inner()) = Some(a);
}

pub fn augen() -> Option<Arc<dyn Augen>> {
    AUGEN.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Hat das Ergebnis schon ein Urteil (z. B. von musik_abspielen, anzeigen oder programm_oeffnen selbst)?
pub fn hat_urteil(out: &str) -> bool {
    let t = out.trim_start();
    [GEPRUEFT, NICHT_GEPRUEFT, NICHT_GESCHAFFT, "NICHT GESTARTET", "NICHT FERTIG", "NICHT GEMACHT"]
        .iter()
        .any(|p| t.starts_with(p))
}

/// Nur lesen, nichts verändern: braucht kein Urteil.
const LESEN: &[&str] = &[
    "andere_ki_fragen", "auftraege_zeigen", "beobachtungen_anzeigen", "bildschirm_ansehen", "boerse", "dateien_finden",
    "desktop_sehen", "discord_lesen", "discord_uebersicht", "email_lesen", "faehigkeit_lesen", "faehigkeiten_liste",
    "finanz_buchungen", "finanzen", "flugzeuge_ueber", "gedaechtnis_suchen", "handy_nachrichten", "hype_spiele",
    "internet_plattform", "internet_suchen", "kalender_anzeigen", "kalender_suchen", "ki_modelle", "liste_anzeigen",
    "musik_laeuft", "nachrichten", "notiz_lesen", "notizen_suchen", "obs_pruefen", "oberflaeche_lesen", "ordner_ansehen",
    "pc_ton_anhoeren", "mithoeren", "raketenstarts", "skill_lesen", "skills_suchen", "stream_chat_lesen", "twitch_pruefen",
    "video_dateien", "video_lesen", "webseite_lesen", "webseite_pruefen", "weg_berechnen", "wetter_ort", "virenscan",
    "sicherheit", "stimmerkennung", "clip", "aaa",
];

/// Schreibt nur in Novas eigene Datenbank/Dateien: Kommt kein Fehler zurück, ist es gespeichert.
const SPEICHERN: &[&str] = &[
    "auftrag_merken", "auftrag_loeschen", "ausgabe_eintragen", "lohn_eintragen", "buchung_aendern", "beobachtung_notieren",
    "beobachtung_erledigen", "tagebuch_eintragen", "getrunken", "fakt_merken", "fakt_vergessen", "kalender_loeschen",
    "verhalten_anpassen", "stimme_zuordnen", "einstellung_aendern", "video_ordner_festlegen", "fokus_setzen",
    "person_merken", "sprechstimme", "faehigkeit_loeschen", "skill_entfernen",
];

/// Geht an einen Dienst im Internet, der den Empfang mit seiner Antwort bestätigt (Discord, Mail-Server, Twitch …).
const DIENST: &[&str] = &[
    "discord_senden", "discord_dm", "email_senden", "stream_chat_schreiben", "stream_info_setzen", "chat_nachricht_loeschen",
    "chat_anpinnen", "chat_moderieren", "obs_steuern", "obs_szene", "obs_modus", "stream_vertretung", "chat_wache",
];

/// Wie Nova ein Werkzeug nachprüft.
#[derive(Debug, Clone, PartialEq)]
pub enum Art {
    /// Nur gelesen: kein Urteil nötig
    Lesen,
    /// In Novas eigener Datenbank gespeichert
    Speichern,
    /// Danach mit einem Lese-Werkzeug nachlesen, ob der Text da (oder weg) ist
    Nachlesen { werkzeug: &'static str, args: Value, suche: String, soll_da_sein: bool },
    /// Ein Dienst im Internet hat den Empfang bestätigt
    Dienst,
    /// Ein Programm wurde gestartet: Ist sein Fenster da?
    Programm(String),
    /// Eine Webseite wurde geöffnet: Ist der Browser mit einer neuen Seite vorne?
    Webseite,
    /// Dateien in den Papierkorb: Sind sie wirklich weg?
    Weg(Vec<String>),
    /// Am Handy übergeben: Das Handy meldet sich selbst
    Handy,
    /// Programme im Hintergrund bedient (agent-desktop)
    Desktop,
    /// Unbekannt (z. B. eine selbst geschriebene Fähigkeit): Nova kann es nicht nachsehen
    Unbekannt,
}

fn text(input: &Value, key: &str) -> String {
    input.get(key).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

/// Welche Art Nachprüfung passt zu diesem Werkzeug?
pub fn art(name: &str, input: &Value) -> Art {
    if LESEN.contains(&name) {
        return Art::Lesen;
    }
    match name {
        "liste_hinzufuegen" | "liste_entfernen" if !text(input, "eintrag").is_empty() => Art::Nachlesen {
            werkzeug: "liste_anzeigen",
            args: json!({"liste": text(input, "liste")}),
            suche: text(input, "eintrag"),
            soll_da_sein: name == "liste_hinzufuegen",
        },
        "kalender_eintragen" if !text(input, "titel").is_empty() => Art::Nachlesen {
            werkzeug: "kalender_suchen",
            args: json!({"suchbegriff": text(input, "titel")}),
            suche: text(input, "titel"),
            soll_da_sein: true,
        },
        "notiz_schreiben" if !text(input, "titel").is_empty() && !text(input, "text").is_empty() => Art::Nachlesen {
            werkzeug: "notiz_lesen",
            args: json!({"titel": text(input, "titel")}),
            // Ein Stück vom Anfang reicht (Markdown-Zeichen können anders gespeichert sein)
            suche: text(input, "text").lines().map(str::trim).find(|l| l.chars().count() >= 4).unwrap_or("").chars().take(40).collect(),
            soll_da_sein: true,
        },
        "programm_starten" | "programm_oeffnen" => Art::Programm(text(input, "name")),
        "obs_starten" => Art::Programm("obs".into()),
        "vtuber_starten" => Art::Programm("vtube studio".into()),
        "webseite_oeffnen" | "citrus_oeffnen" | "email_oeffnen" => Art::Webseite,
        "dateien_loeschen" => Art::Weg(
            input["pfade"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        ),
        "handy_steuern" => Art::Handy,
        "desktop_bedienen" => Art::Desktop,
        _ if SPEICHERN.contains(&name) => Art::Speichern,
        _ if DIENST.contains(&name) => Art::Dienst,
        _ => Art::Unbekannt,
    }
}

/// Kleinbuchstaben, nur Buchstaben/Ziffern (für den Vergleich von Namen).
fn glatt(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Gehört das Fenster zu dem Programm, das er wollte? „Epic Games“ ↔ EpicGamesLauncher, „Rechner“ ↔ Titel „Rechner“.
pub fn fenster_passt(f: &Fenster, wunsch: &str) -> bool {
    let w = glatt(wunsch);
    if w.chars().count() < 3 {
        return false;
    }
    let (app, titel) = (glatt(&f.app), glatt(&f.titel));
    if app.contains(&w) || titel.contains(&w) || (app.chars().count() >= 4 && w.contains(&app)) {
        return true;
    }
    // Ein längeres Wort des Wunsches reicht („Google Chrome“ → chrome)
    wunsch.split_whitespace().map(glatt).filter(|t| t.chars().count() >= 4).any(|t| app.contains(&t) || titel.contains(&t))
}

const BROWSER: &[&str] = &["chrome", "msedge", "edge", "firefox", "opera", "brave", "vivaldi", "arc", "zen", "browser"];

fn ist_browser(f: &Fenster) -> bool {
    let a = f.app.to_lowercase();
    BROWSER.iter().any(|b| a.contains(b))
}

/// Wartet (höchstens `ms`), bis ein Fenster des Programms da ist. Neu aufgegangene Fenster zählen auch, wenn der Name
/// nicht passt, sie aber vorne sind (ein Spiel heißt oft anders als sein Startmenü-Eintrag).
/// Some(fenster) = gesehen, None = nicht gesehen.
pub fn warte_auf_programm(augen: &dyn Augen, wunsch: &str, vorher: &[Fenster], ms: u64) -> Option<Fenster> {
    let start = Instant::now();
    loop {
        if let Some(liste) = augen.fenster() {
            if let Some(f) = liste.iter().find(|f| fenster_passt(f, wunsch) && f.vorne) {
                return Some(f.clone());
            }
            if let Some(f) = liste.iter().find(|f| f.vorne && !vorher.iter().any(|v| v.id == f.id) && !f.titel.trim().is_empty()) {
                return Some(f.clone());
            }
            // Schon da, aber nicht vorne (z. B. im Hintergrund gestartet): nach einer Weile zählt das auch
            if start.elapsed() > Duration::from_millis(ms / 2) {
                if let Some(f) = liste.iter().find(|f| fenster_passt(f, wunsch)) {
                    return Some(f.clone());
                }
            }
        }
        if start.elapsed() >= Duration::from_millis(ms) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(90));
    }
}

/// Wartet, bis ein Browser mit einer neuen Seite da ist (neues Fenster oder neuer Titel).
pub fn warte_auf_seite(augen: &dyn Augen, vorher: &[Fenster], ms: u64) -> Option<Fenster> {
    let start = Instant::now();
    loop {
        if let Some(liste) = augen.fenster() {
            let neu = liste.iter().find(|f| ist_browser(f) && !vorher.iter().any(|v| v.id == f.id && v.titel == f.titel));
            if let Some(f) = neu {
                return Some(f.clone());
            }
        }
        if start.elapsed() >= Duration::from_millis(ms) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(90));
    }
}

/// Der Zustand vor einer Aktion (nur wo es für den Vergleich danach gebraucht wird).
pub fn vorher(art: &Art) -> Vec<Fenster> {
    match art {
        Art::Programm(_) | Art::Webseite | Art::Desktop => augen().and_then(|a| a.fenster()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn kurz(s: &str, n: usize) -> String {
    let t: String = s.trim().chars().take(n).collect();
    if s.trim().chars().count() > n { format!("{t} …") } else { t }
}

/// Was hat desktop_bedienen getan? (Befehl, Argumente) je Schritt.
fn desktop_schritte(input: &Value) -> Vec<(String, Vec<String>)> {
    let eins = |v: &Value| {
        let b = v.get("befehl").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let a: Vec<String> = match v.get("argumente") {
            Some(Value::Array(a)) => a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect(),
            Some(Value::String(s)) => vec![s.clone()],
            _ => vec![],
        };
        (b, a)
    };
    match input.get("schritte").and_then(Value::as_array) {
        Some(l) if !l.is_empty() => l.iter().map(eins).collect(),
        _ => vec![eins(input)],
    }
}

/// Das Programm eines Schritts (`--app X` oder das erste freie Wort bei launch/close-app).
fn schritt_app(args: &[String]) -> Option<String> {
    args.iter()
        .position(|a| a == "--app")
        .and_then(|i| args.get(i + 1).cloned())
        .or_else(|| args.iter().find(|a| !a.starts_with('-') && !a.starts_with('@')).cloned())
}

/// Prüft eine Aktion nach und setzt das Urteil an den Anfang des Ergebnisses. `vorher` kommt aus [`vorher`].
pub async fn nachpruefen(registry: &Registry, name: &str, input: &Value, art: &Art, vorher: Vec<Fenster>, out: String, fehler: bool) -> String {
    if hat_urteil(&out) || *art == Art::Lesen && !fehler {
        return out;
    }
    if fehler {
        // Blockiert ist kein „nicht geschafft“ im Sinne eines Versuchs, aber genauso wenig erledigt
        return format!("{NICHT_GESCHAFFT}: {out}");
    }
    let augen = augen();
    match art {
        Art::Lesen => out,
        Art::Speichern => format!("{GEPRUEFT}: gespeichert (Novas Datenbank hat es bestätigt). {out}"),
        Art::Dienst => format!("{GEPRUEFT}: Der Dienst hat es angenommen und bestätigt. {out}"),
        Art::Nachlesen { werkzeug, args, suche, soll_da_sein } => {
            let (gelesen, lese_fehler) = registry.call(werkzeug, args).await;
            let da = gelesen.to_lowercase().contains(&suche.to_lowercase());
            if lese_fehler {
                format!("{NICHT_GEPRUEFT}: ausgeführt, aber beim Nachlesen kam ein Fehler ({}). {out}", kurz(&gelesen, 120))
            } else if da == *soll_da_sein {
                let was = if *soll_da_sein { "steht jetzt wirklich drin" } else { "ist wirklich weg" };
                format!("{GEPRUEFT}: nachgelesen – „{}“ {was}. {out}", kurz(suche, 60))
            } else {
                let was = if *soll_da_sein { "steht beim Nachlesen NICHT drin" } else { "steht beim Nachlesen immer noch drin" };
                format!("{NICHT_GESCHAFFT}: „{}“ {was}. Sag ihm das ehrlich. ({out})", kurz(suche, 60))
            }
        }
        Art::Programm(wunsch) => {
            let Some(a) = augen else {
                return format!("{NICHT_GEPRUEFT}: Start angestoßen, nachsehen geht hier nicht. {out}");
            };
            // Den Namen aus dem Ergebnis nehmen, wenn das Werkzeug das echte Programm nennt („Steam ist offen.“)
            let wunsch = if wunsch.is_empty() { out.split_whitespace().next().unwrap_or("").to_string() } else { wunsch.clone() };
            let w = wunsch.clone();
            let gesehen = tokio::task::spawn_blocking(move || warte_auf_programm(a.as_ref(), &w, &vorher, 3000)).await.ok().flatten();
            match gesehen {
                Some(f) => format!("{GEPRUEFT}: Das Fenster „{}“ ({}) ist offen{}.", kurz(&f.titel, 80), f.app, if f.vorne { " und vorne" } else { "" }),
                None => format!(
                    "{NICHT_GEPRUEFT}: {wunsch} wurde gestartet, aber nach 3 Sekunden ist noch kein Fenster zu sehen (lädt vielleicht \
                     noch, oder es startet nur im Infobereich). Sag ihm ehrlich, dass es gerade startet – nicht, dass es offen ist."
                ),
            }
        }
        Art::Webseite => {
            let Some(a) = augen else {
                return format!("{NICHT_GEPRUEFT}: an den Browser gegeben, nachsehen geht hier nicht. {out}");
            };
            let gesehen = tokio::task::spawn_blocking(move || warte_auf_seite(a.as_ref(), &vorher, 2500)).await.ok().flatten();
            match gesehen {
                Some(f) => format!("{GEPRUEFT}: Im Browser ist die Seite aufgegangen („{}“). {out}", kurz(&f.titel, 80)),
                None => format!("{NICHT_GEPRUEFT}: an den Browser gegeben, aber nach 2,5 Sekunden sehe ich dort keine neue Seite. Sag ihm das ehrlich. {out}"),
            }
        }
        Art::Weg(pfade) => {
            let noch_da: Vec<&String> = pfade.iter().filter(|p| std::path::Path::new(p.as_str()).exists()).collect();
            if pfade.is_empty() {
                format!("{NICHT_GEPRUEFT}: {out}")
            } else if noch_da.is_empty() {
                format!("{GEPRUEFT}: nachgesehen – die Dateien sind nicht mehr da (im Papierkorb). {out}")
            } else {
                format!(
                    "{NICHT_GESCHAFFT}: nachgesehen – noch da: {}. Sag ihm das ehrlich. ({out})",
                    noch_da.iter().map(|p| p.as_str()).collect::<Vec<_>>().join(", ")
                )
            }
        }
        Art::Handy => format!(
            "{NICHT_GEPRUEFT}: Der Auftrag ist ans Handy übergeben; ob es dort klappt, meldet das Handy gleich selbst. Sag nur, dass \
             du es ans Handy gegeben hast – nicht, dass es erledigt ist. {out}"
        ),
        Art::Desktop => desktop_urteil(augen.as_deref(), input, vorher, out).await,
        Art::Unbekannt => {
            let _ = name;
            // Nennt das Ergebnis Dateien, die jetzt da sein sollten (Bild, Video, Untertitel)? Dann die nachsehen.
            let pfade = dateipfade(&out);
            if !pfade.is_empty() {
                let fehlen: Vec<&String> = pfade.iter().filter(|p| !std::path::Path::new(p.as_str()).exists()).collect();
                return if fehlen.is_empty() {
                    format!("{GEPRUEFT}: nachgesehen – die Datei ist da. {out}")
                } else {
                    format!("{NICHT_GESCHAFFT}: Die Datei {} gibt es nicht. Sag ihm das ehrlich. ({out})", fehlen[0])
                };
            }
            format!(
                "{NICHT_GEPRUEFT}: ausgeführt, aber Nova kann das Ergebnis nicht selbst nachsehen. Sag nicht „erledigt“, sondern was du \
                 getan hast – oder sieh mit einem passenden Werkzeug nach. {out}"
            )
        }
    }
}

/// Nach desktop_bedienen: geschlossene Programme weg? gestartete da? getippter Text im neuen Zustand zu sehen?
async fn desktop_urteil(augen: Option<&dyn Augen>, input: &Value, vorher: Vec<Fenster>, out: String) -> String {
    let schritte = desktop_schritte(input);
    let mut gut = Vec::new();
    let mut schlecht = Vec::new();
    let mut offen = false;
    let jetzt = augen.and_then(|a| a.fenster());
    for (befehl, args) in &schritte {
        let app = schritt_app(args).unwrap_or_default();
        match befehl.as_str() {
            "close-app" if !app.is_empty() => match &jetzt {
                Some(l) if l.iter().any(|f| fenster_passt(f, &app)) => schlecht.push(format!("{app} ist noch offen")),
                Some(_) => gut.push(format!("{app} ist zu")),
                None => offen = true,
            },
            "launch" | "focus-window" if !app.is_empty() => match &jetzt {
                Some(l) if l.iter().any(|f| fenster_passt(f, &app)) => gut.push(format!("{app} ist offen")),
                Some(l) if l.iter().any(|f| f.vorne && !vorher.iter().any(|v| v.id == f.id)) => gut.push("ein neues Fenster ist vorne".into()),
                Some(_) => schlecht.push(format!("von {app} ist kein Fenster zu sehen")),
                None => offen = true,
            },
            "type" | "set-value" => {
                // Der Text ist das letzte freie Argument; im neuen Zustand (den das Werkzeug mitliefert) nachsehen
                let t = args.iter().rev().find(|a| !a.starts_with('-') && !a.starts_with('@')).cloned().unwrap_or_default();
                let stueck: String = t.trim().chars().take(30).collect();
                if stueck.chars().count() >= 3 && out.contains("So sieht") {
                    if out.to_lowercase().contains(&stueck.to_lowercase()) {
                        gut.push(format!("„{}“ steht jetzt drin", kurz(&stueck, 30)));
                    } else {
                        schlecht.push(format!("„{}“ ist im neuen Zustand nicht zu sehen", kurz(&stueck, 30)));
                    }
                } else {
                    offen = true;
                }
            }
            "wait" | "scroll" | "scroll-to" => {}
            _ => offen = true,
        }
    }
    if !schlecht.is_empty() {
        format!("{NICHT_GESCHAFFT}: nachgesehen – {}. Sag ihm das ehrlich oder versuch einen anderen Weg.\n{out}", schlecht.join(", "))
    } else if !offen && !gut.is_empty() {
        format!("{GEPRUEFT}: nachgesehen – {}.\n{out}", gut.join(", "))
    } else if out.contains("So sieht") {
        format!(
            "{NICHT_GEPRUEFT}: ausgeführt{}. Schau im neuen Zustand unten nach, ob das Ziel wirklich erreicht ist, bevor du „erledigt“ sagst.\n{out}",
            if gut.is_empty() { String::new() } else { format!(" ({})", gut.join(", ")) }
        )
    } else {
        format!("{NICHT_GEPRUEFT}: ausgeführt, aber nicht nachgesehen. Sag nicht „erledigt“, bevor du es mit desktop_sehen geprüft hast.\n{out}")
    }
}

/// Dateipfade in einem Ergebnis (Windows „C:\…\x.png“ oder „/…/x.mp4“), nur mit Endung.
pub fn dateipfade(out: &str) -> Vec<String> {
    out.split(['"', '„', '“', '\n', '(', ')', '`'])
        .flat_map(|teil| teil.split(": ").map(str::trim).collect::<Vec<_>>())
        .map(|t| t.trim_end_matches(['.', ',', ';', '!']).trim())
        .filter(|t| {
            let win = t.len() > 3 && t.as_bytes()[1] == b':' && t.as_bytes()[2] == b'\\' && t.as_bytes()[0].is_ascii_alphabetic();
            let unix = t.starts_with('/') && t.matches('/').count() >= 2;
            let endung = std::path::Path::new(t).extension().is_some_and(|e| (1..=5).contains(&e.len()) && e.to_string_lossy().chars().all(|c| c.is_ascii_alphanumeric()));
            (win || unix) && endung && (win || !t.contains(' '))
        })
        .map(str::to_string)
        .take(3)
        .collect()
}

/// Ein Urteil aus einem Ergebnis (für den Gegencheck am Ende).
#[derive(Debug, Clone, PartialEq)]
pub struct Nachweis {
    pub werkzeug: String,
    pub geprueft: bool,
    pub geschafft: bool,
    pub grund: String,
}

pub fn nachweis(werkzeug: &str, out: &str) -> Option<Nachweis> {
    let t = out.trim_start();
    let grund = |p: &str| kurz(t.trim_start_matches(p).trim_start_matches(':').trim(), 140);
    if t.starts_with(NICHT_GESCHAFFT) || t.starts_with("NICHT GESTARTET") || t.starts_with("NICHT FERTIG") || t.starts_with("NICHT GEMACHT") {
        let p = t.split(':').next().unwrap_or("");
        Some(Nachweis { werkzeug: werkzeug.into(), geprueft: true, geschafft: false, grund: grund(p) })
    } else if t.starts_with(NICHT_GEPRUEFT) {
        Some(Nachweis { werkzeug: werkzeug.into(), geprueft: false, geschafft: true, grund: grund(NICHT_GEPRUEFT) })
    } else if t.starts_with(GEPRUEFT) {
        Some(Nachweis { werkzeug: werkzeug.into(), geprueft: true, geschafft: true, grund: String::new() })
    } else {
        None
    }
}

/// Behauptet die Antwort, dass etwas erledigt ist?
pub fn behauptet_erfolg(antwort: &str) -> bool {
    let a = antwort.to_lowercase();
    let verneint = ["nicht", "leider", "klappt nicht", "ging nicht", "hat nicht", "kein ", "keine ", "noch nicht", "fehlgeschlagen"];
    if verneint.iter().any(|v| a.contains(v)) {
        return false;
    }
    [
        "erledigt", "gemacht", "geschafft", "ist offen", "ist jetzt", "ist nun", "ist zu", "läuft", "gesendet", "geschickt",
        "eingetragen", "gespeichert", "gelöscht", "geöffnet", "hinzugefügt", "fertig", "done", "passt", "hab ich", "habe ich",
    ]
    .iter()
    .any(|w| a.contains(w))
}

/// Die zweite Kontrolle am Ende eines Auftrags: Sagt die Antwort „erledigt“, obwohl eine Aktion laut Nachprüfung
/// NICHT geklappt hat? Dann ein ehrlicher Nachsatz, der gesagt wird. None = Antwort ist in Ordnung.
pub fn gegencheck(antwort: &str, nachweise: &[Nachweis]) -> Option<String> {
    let kaputt: Vec<&Nachweis> = nachweise.iter().filter(|n| !n.geschafft).collect();
    // Nur wenn die LETZTE Nachprüfung scheiterte: Danach einen zweiten, erfolgreichen Weg zu finden, ist gut so.
    let letzte = nachweise.last()?;
    if kaputt.is_empty() || letzte.geschafft || !behauptet_erfolg(antwort) {
        return None;
    }
    let g = if letzte.grund.is_empty() { "ich konnte es nicht bestätigen".to_string() } else { letzte.grund.clone() };
    let g = g.split(". Sag ihm").next().unwrap_or(&g).trim_end_matches('.').to_string();
    Some(format!("Moment, ich muss mich korrigieren: Das hat laut meiner Nachprüfung nicht geklappt – {g}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{tool, Plugin, ToolError};
    use std::sync::Mutex;

    fn f(id: isize, app: &str, titel: &str, vorne: bool) -> Fenster {
        Fenster { id, app: app.into(), titel: titel.into(), vorne }
    }

    struct Fest(Mutex<Vec<Vec<Fenster>>>);
    impl Augen for Fest {
        fn fenster(&self) -> Option<Vec<Fenster>> {
            let mut l = self.0.lock().unwrap();
            Some(if l.len() > 1 { l.remove(0) } else { l[0].clone() })
        }
    }

    #[test]
    fn programmfenster_erkennen() {
        assert!(fenster_passt(&f(1, "EpicGamesLauncher", "Epic Games Launcher", true), "Epic Games"));
        assert!(fenster_passt(&f(1, "ApplicationFrameHost", "Rechner", true), "Rechner"));
        assert!(fenster_passt(&f(1, "chrome", "YouTube - Google Chrome", true), "Google Chrome"));
        assert!(fenster_passt(&f(1, "steamwebhelper", "Steam", true), "steam"));
        assert!(!fenster_passt(&f(1, "chrome", "Nova lernen – YouTube", true), "Paint"));
        assert!(!fenster_passt(&f(1, "x", "y", true), "ab"));
    }

    #[test]
    fn wartet_bis_das_fenster_kommt() {
        let vorher = vec![f(1, "explorer", "Downloads", true)];
        let a = Fest(Mutex::new(vec![vorher.clone(), vorher.clone(), vec![vorher[0].clone(), f(2, "Steam", "Steam", true)]]));
        assert_eq!(warte_auf_programm(&a, "Steam", &vorher, 2000).map(|w| w.id), Some(2));
        // Kommt nie: ehrlich None (nach der Wartezeit)
        let a = Fest(Mutex::new(vec![vorher.clone()]));
        let t = Instant::now();
        assert_eq!(warte_auf_programm(&a, "Steam", &vorher, 300), None);
        assert!(t.elapsed() >= Duration::from_millis(300));
        // Browser: gleiche Fenster, neuer Titel = neue Seite
        let b0 = vec![f(5, "chrome", "Neuer Tab - Google Chrome", true)];
        let a = Fest(Mutex::new(vec![b0.clone(), vec![f(5, "chrome", "CitrusTools - Google Chrome", true)]]));
        assert!(warte_auf_seite(&a, &b0, 1000).is_some());
    }

    #[test]
    fn arten() {
        assert_eq!(art("internet_suchen", &json!({})), Art::Lesen);
        assert_eq!(art("fakt_merken", &json!({})), Art::Speichern);
        assert_eq!(art("discord_senden", &json!({})), Art::Dienst);
        assert_eq!(art("handy_steuern", &json!({})), Art::Handy);
        assert_eq!(art("programm_oeffnen", &json!({"name": "Steam"})), Art::Programm("Steam".into()));
        assert_eq!(art("meine_faehigkeit", &json!({})), Art::Unbekannt);
        assert!(matches!(art("liste_hinzufuegen", &json!({"liste": "einkauf", "eintrag": "Milch"})), Art::Nachlesen { soll_da_sein: true, .. }));
        assert!(matches!(art("liste_entfernen", &json!({"liste": "einkauf", "eintrag": "Milch"})), Art::Nachlesen { soll_da_sein: false, .. }));
    }

    struct Liste(Mutex<Vec<String>>, bool);
    impl Plugin for Liste {
        fn name(&self) -> &str {
            "liste"
        }
        fn tools(&self) -> Vec<Value> {
            vec![tool("liste_hinzufuegen", "", json!({}), &[]), tool("liste_anzeigen", "", json!({}), &[])]
        }
        fn handle(&self, t: &str, a: &Value) -> Result<String, ToolError> {
            if t == "liste_hinzufuegen" {
                if self.1 {
                    self.0.lock().unwrap().push(a["eintrag"].as_str().unwrap().into());
                }
                return Ok("Hinzugefügt.".into());
            }
            Ok(self.0.lock().unwrap().join("\n"))
        }
    }

    #[tokio::test]
    async fn liest_nach_und_sagt_die_wahrheit() {
        for (speichert, erwartet) in [(true, GEPRUEFT), (false, NICHT_GESCHAFFT)] {
            let mut r = Registry::new();
            r.register(Arc::new(Liste(Mutex::new(vec![]), speichert))).unwrap();
            let input = json!({"liste": "einkauf", "eintrag": "Milch"});
            let (out, err) = r.call("liste_hinzufuegen", &input).await;
            let a = art("liste_hinzufuegen", &input);
            let u = nachpruefen(&r, "liste_hinzufuegen", &input, &a, vec![], out, err).await;
            assert!(u.starts_with(erwartet), "{u}");
        }
    }

    #[tokio::test]
    async fn fehler_urteile_und_schon_gepruefte() {
        let r = Registry::new();
        let u = nachpruefen(&r, "x", &json!({}), &Art::Unbekannt, vec![], "kaputt".into(), true).await;
        assert!(u.starts_with(NICHT_GESCHAFFT));
        let u = nachpruefen(&r, "musik_abspielen", &json!({}), &Art::Unbekannt, vec![], "GEPRÜFT: läuft X".into(), false).await;
        assert_eq!(u, "GEPRÜFT: läuft X");
        let u = nachpruefen(&r, "internet_suchen", &json!({}), &Art::Lesen, vec![], "Treffer".into(), false).await;
        assert_eq!(u, "Treffer");
        let u = nachpruefen(&r, "handy_steuern", &json!({}), &Art::Handy, vec![], "Ans Handy geschickt.".into(), false).await;
        assert!(u.starts_with(NICHT_GEPRUEFT));
        let u = nachpruefen(&r, "faehigkeit_x", &json!({}), &Art::Unbekannt, vec![], "lief".into(), false).await;
        assert!(u.starts_with(NICHT_GEPRUEFT));
    }

    #[tokio::test]
    async fn papierkorb_und_dateien() {
        let dir = std::env::temp_dir().join(format!("nova_np_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let da = dir.join("bild.png");
        std::fs::write(&da, b"x").unwrap();
        let weg = dir.join("weg.txt");
        let r = Registry::new();
        let p = |x: &std::path::Path| x.to_string_lossy().to_string();
        let u = nachpruefen(&r, "dateien_loeschen", &json!({}), &Art::Weg(vec![p(&weg)]), vec![], "1 im Papierkorb".into(), false).await;
        assert!(u.starts_with(GEPRUEFT), "{u}");
        let u = nachpruefen(&r, "dateien_loeschen", &json!({}), &Art::Weg(vec![p(&da)]), vec![], "1 im Papierkorb".into(), false).await;
        assert!(u.starts_with(NICHT_GESCHAFFT), "{u}");
        let u = nachpruefen(&r, "bild_erstellen", &json!({}), &Art::Unbekannt, vec![], format!("Bild gespeichert: {}", p(&da)), false).await;
        assert!(u.starts_with(GEPRUEFT), "{u}");
        let u = nachpruefen(&r, "bild_erstellen", &json!({}), &Art::Unbekannt, vec![], format!("Bild gespeichert: {}", p(&weg)), false).await;
        assert!(u.starts_with(NICHT_GESCHAFFT), "{u}");
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(dateipfade("Gespeichert: C:\\Users\\varo\\Videos\\clip.mp4."), vec!["C:\\Users\\varo\\Videos\\clip.mp4"]);
        assert!(dateipfade("Läuft gut, 3.5 Sekunden").is_empty());
    }

    #[tokio::test]
    async fn desktop_schliessen_und_tippen() {
        let a: Arc<dyn Augen> = Arc::new(Fest(Mutex::new(vec![vec![f(1, "Spotify", "Spotify Premium", false)]])));
        let input = json!({"schritte": [{"befehl": "close-app", "argumente": ["Spotify"]}]});
        let u = desktop_urteil(Some(a.as_ref()), &input, vec![], "Schritt 1 (close-app): ok".into()).await;
        assert!(u.starts_with(NICHT_GESCHAFFT) && u.contains("Spotify ist noch offen"), "{u}");
        let leer: Arc<dyn Augen> = Arc::new(Fest(Mutex::new(vec![vec![]])));
        let u = desktop_urteil(Some(leer.as_ref()), &input, vec![], "ok".into()).await;
        assert!(u.starts_with(GEPRUEFT), "{u}");
        let input = json!({"befehl": "type", "argumente": ["@e3", "Hallo Luigi"], "ansehen": true});
        let mit = "Schritt 1 (type): ok\n--- So sieht Discord jetzt aus ---\n textbox \"Hallo Luigi\"";
        assert!(desktop_urteil(None, &input, vec![], mit.into()).await.starts_with(GEPRUEFT));
        let ohne = "Schritt 1 (type): ok\n--- So sieht Discord jetzt aus ---\n textbox \"\"";
        assert!(desktop_urteil(None, &input, vec![], ohne.into()).await.starts_with(NICHT_GESCHAFFT));
        let klick = json!({"befehl": "click", "argumente": ["@e9"]});
        assert!(desktop_urteil(None, &klick, vec![], mit.into()).await.starts_with(NICHT_GEPRUEFT));
    }

    #[test]
    fn zweite_kontrolle_am_ende() {
        let n = |ok: bool| Nachweis { werkzeug: "programm_oeffnen".into(), geprueft: true, geschafft: ok, grund: "von Steam ist kein Fenster zu sehen. Sag ihm das ehrlich.".into() };
        assert!(gegencheck("Steam ist offen.", &[n(false)]).unwrap().contains("kein Fenster"));
        assert_eq!(gegencheck("Steam geht leider nicht auf.", &[n(false)]), None);
        // Erst gescheitert, dann anders geschafft: in Ordnung
        assert_eq!(gegencheck("Erledigt.", &[n(false), n(true)]), None);
        assert_eq!(gegencheck("Erledigt.", &[]), None);
        assert_eq!(nachweis("x", "NICHT GESCHAFFT: weg").map(|n| n.geschafft), Some(false));
        assert_eq!(nachweis("x", "GEPRÜFT: da").map(|n| n.geschafft), Some(true));
        assert_eq!(nachweis("x", "Treffer"), None);
    }
}
