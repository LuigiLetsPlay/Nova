//! Novas „Hände“ am PC: Das Live-Gespräch klickt, tippt und öffnet direkt (siehe `nova_core::hand`).
//!
//! Ablauf pro Schritt: prüfen (gestoppt? gesperrt? hat er selbst zur Maus gegriffen?), ausführen, kurz warten,
//! Bildschirm fotografieren, Bild + kurzer Text zurück an das Live-Modell. Keine zweite KI dazwischen.
//!
//! Sicherungen, die immer gelten:
//! - Esc oder der Stopp-Knopf in der Leiste halten alles an, bis er wieder etwas sagt.
//! - Bewegt er GERADE selbst die Maus, wartet Nova, bis sie ruhig ist, und macht dann weiter (wie Skydive: „resume
//!   when you pause“). Kein Dauer-Stopp mehr, nur weil der Zeiger woanders steht als vorhin.
//! - Die Spiel-Sperre aus `hintergrund` gilt hier NICHT: Diese Schritte kommen direkt aus seinem gesprochenen Befehl.
//!   (Sie bleibt für alles, was Nova von sich aus oder im Hintergrund tut.)
//! - Höchstens `MAX_SCHRITTE` Schritte pro Wunsch; gespeicherte Schlüssel werden nie getippt.
//! - Solange Nova steuert, lassen sich Novas eigene Freigaben nicht anklicken (`control_active`).

use crate::computer::Control;
use crate::{desktop, AppState};
use nova_core::computer::{ComputerDriver, ComputerOutput};
use nova_core::hand::{self, Budget, Schritt};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::State;

/// Nova hat vor und nach dem Zeichnen ein Foto verglichen: An der Stelle hat sich nichts geändert.
/// Wenn ein Name nicht in der Knopf-Liste steht: Spiele (Minecraft …) und manche Programme melden gar keine Knöpfe,
/// das Gesuchte ist trotzdem im Bild. Früher sagte Nova dann „ich find Blockify nicht“, obwohl es ganz oben stand.
const BILD_STATT_LISTE: &str = "Das heißt NICHT, dass es fehlt: Spiele wie Minecraft und viele Programme melden ihre Knöpfe gar nicht. \
    Schau jetzt GENAU ins neue Bild (auch ganz oben und am Rand). Siehst du es dort, klick es mit pc_klick an (Einträge in Listen wie einer \
    Serverliste: pc_doppelklick, oder anklicken und dann den Knopf darunter, z. B. „Join Server“). Sag nur, dass es nicht da ist, wenn es \
    auch im Bild wirklich nicht zu sehen ist. Steht es in der Liste unten unter anderem Namen, nimm diesen.";

/// So lange bleibt ein ausdrücklich gewählter Bildschirm (z. B. sein Zweitbildschirm) gewählt, nachdem zuletzt dort gearbeitet wurde.
const BILDSCHIRM_MERKEN: Duration = Duration::from_secs(90);
const LEERES_BLATT: &str = "Die Maus ist die Striche gefahren, aber auf dem Bildschirm hat sich dort NICHTS verändert – es ist nichts gezeichnet.     Sag ihm das ehrlich und behaupte nicht, es sei etwas zu sehen. Mögliche Gründe: Die Stelle liegt nicht in der Zeichenfläche,     es ist kein Stift oder Pinsel gewählt, oder das Malprogramm ist nicht vorne. Schau mit pc_schauen genau hin und versuch es anders.";

const GESTOPPT: &str = "Gestoppt: Er hat Esc oder Stopp gedrückt. Fass nichts mehr an, sag ihm in einem kurzen Satz, dass du aufgehört hast, und warte, bis er wieder etwas sagt.";

/// Ohne neuen Schritt endet die Steuerung nach dieser Zeit von selbst (Leiste weg).
const RUHE: Duration = Duration::from_secs(12);
/// So lange zeigt Nova vor einem endgültigen Klick an, was gleich passiert
const BEDENKZEIT: Duration = Duration::from_millis(2500);

/// Billiger Fingerabdruck eines Bildes (Länge + Stichproben), um „hat sich nichts geändert“ zu erkennen.
fn fingerabdruck(b64: &str) -> u64 {
    let b = b64.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ b.len() as u64;
    let schritt = (b.len() / 4096).max(1);
    for i in (0..b.len()).step_by(schritt) {
        h = (h ^ b[i] as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}
/// Genauer Fingerabdruck über alle Bytes: gleich = das Bild ist Pixel für Pixel dasselbe.
fn genau(b64: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    if b64.is_empty() {
        return 0;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b64.hash(&mut h);
    h.finish()
}

/// Hat die Aktion etwas am Bildschirm verändern sollen (Klick, Tippen, Taste, Element drücken, Folge)?
fn soll_sichtbar_wirken(s: &Schritt) -> bool {
    match s {
        Schritt::Treiber { aktion, .. } => matches!(*aktion, "left_click" | "right_click" | "double_click" | "triple_click" | "middle_click" | "type" | "key" | "left_click_drag"),
        Schritt::Element { .. } | Schritt::Folge(_) => true,
        _ => false,
    }
}

pub struct Hand {
    pub control: Arc<Control>,
    start: Instant,
    /// Eine Steuer-Runde läuft (Leiste sichtbar)
    sitzung: AtomicBool,
    /// Zeitpunkt des letzten Schritts (ms seit `start`)
    zuletzt: AtomicU64,
    /// Er hat gestoppt (Esc, Stopp-Knopf, „Nova stopp“): nichts mehr anfassen, bis er wieder etwas sagt
    losgelassen: AtomicBool,
    /// Wann er gestoppt hat (ms seit `start`)
    gestoppt_am: AtomicU64,
    budget: Mutex<Budget>,
    /// Zählt die Markierungen (die neueste bestimmt, wann das Zeige-Fenster wieder verschwindet)
    zeiger_nr: AtomicU64,
    /// Gerade läuft ein Schritt (dann kein Zwischenbild)
    arbeitet: AtomicBool,
    /// Wann das Modell zuletzt ausdrücklich einen Bildschirm gewählt hat (ms seit `start`, 0 = nie). Solange das frisch
    /// ist, springt Nova nicht von selbst zum Bildschirm mit dem vorderen Fenster zurück – sonst galten Klicks, die das
    /// Modell im Bild des Zweitbildschirms gezielt hat, plötzlich für den Hauptbildschirm.
    bildschirm_gewaehlt: AtomicU64,
    /// Fingerabdruck des zuletzt geschickten Bildes: Ein Zwischenbild geht nur raus, wenn sich etwas geändert hat
    letztes_bild: AtomicU64,
    /// Genauer Fingerabdruck (alle Bytes) des Bildes, das das Modell zuletzt bekam: für „hat sich gar nichts getan?“
    letztes_genau: AtomicU64,
    /// Die Bedienelemente, die das Modell zuletzt gezeigt bekam: Ein Klick darauf braucht kein neues Durchsuchen
    gemerkt: Mutex<Option<Gemerkt>>,
    /// Die Beschriftung des Elements, das dieser Schritt gedrückt hat (für „gelernte Wege“: Namen statt Koordinaten)
    gedrueckt: Mutex<Option<String>>,
}

/// Die zuletzt gelesene Liste der Bedienelemente eines Fensters.
struct Gemerkt {
    fenster: isize,
    rect: (i32, i32, i32, i32),
    /// Der Bereich des Bildschirms, den das Modell dazu gesehen hat (x, y, Breite, Höhe)
    bild: (i32, i32, u32, u32),
    elemente: Vec<crate::hintergrund::Element>,
}

fn sperre<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// „1024x576“ aus dem Treiber lesen.
pub fn groesse_lesen(text: &str) -> Option<(u32, u32)> {
    let (b, h) = text.trim().split_once('x')?;
    Some((b.parse().ok()?, h.parse().ok()?))
}

/// Die Bedienelemente als kurze Liste für das Modell: Nummer, Art, Name und die Mitte im Bild (0–1000).
/// Erst alles Bedienbare, dann (wenn noch Platz ist) reine Texte. Nur was im Bild liegt.
pub fn elemente_zeilen(liste: &[crate::hintergrund::Element], bild: (i32, i32, u32, u32), hoechstens: usize, zeichen: usize) -> String {
    let mut zeilen: Vec<String> = Vec::new();
    let mut laenge = 0;
    for nur_text in [false, true] {
        for e in liste.iter().filter(|e| (e.art == "Text") == nur_text) {
            let (mx, my) = ((e.rect.0 + e.rect.2) / 2, (e.rect.1 + e.rect.3) / 2);
            let Some((x, y)) = hand::echt_ins_raster(mx, my, bild) else { continue };
            let z = format!("[{}] {} „{}“ ({x}, {y})", e.nr, crate::hintergrund::art_kurz(&e.art), e.name);
            if zeilen.len() >= hoechstens || laenge + z.len() > zeichen {
                return zeilen.join("\n");
            }
            laenge += z.len() + 1;
            zeilen.push(z);
        }
    }
    zeilen.join("\n")
}

impl Hand {
    pub fn new(control: Arc<Control>) -> Arc<Self> {
        Arc::new(Self {
            control,
            start: Instant::now(),
            sitzung: AtomicBool::new(false),
            zuletzt: AtomicU64::new(0),
            losgelassen: AtomicBool::new(false),
            gestoppt_am: AtomicU64::new(0),
            budget: Mutex::new(Budget::default()),
            zeiger_nr: AtomicU64::new(0),
            arbeitet: AtomicBool::new(false),
            bildschirm_gewaehlt: AtomicU64::new(0),
            letztes_bild: AtomicU64::new(0),
            letztes_genau: AtomicU64::new(0),
            gemerkt: Mutex::new(None),
            gedrueckt: Mutex::new(None),
        })
    }

    fn jetzt(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// Er hat einen neuen Wunsch gesagt: Zähler zurück, Stopp und „losgelassen“ aufheben.
    pub fn neu(&self, gehirn_arbeitet: bool) {
        sperre(&self.budget).neu();
        self.losgelassen.store(false, Ordering::SeqCst);
        // Die Stopp-Flagge teilt sich die Hand mit dem Gehirn: nur aufheben, wenn dort gerade nichts läuft
        if !gehirn_arbeitet {
            self.control.stop.store(false, Ordering::SeqCst);
        }
    }

    /// Bewegt er die Maus gerade selbst? Dann nicht dazwischenfunken: warten, bis sie kurz ruhig ist, und dann
    /// weitermachen. Nur wenn er mehrere Sekunden am Stück weiterbewegt, wird dieser eine Schritt ausgelassen.
    fn warte_auf_ruhige_maus(&self) -> Result<(), String> {
        let erste = crate::computer::zeiger_roh();
        std::thread::sleep(Duration::from_millis(40));
        let mut letzte = crate::computer::zeiger_roh();
        if !hand::maus_in_bewegung(erste, letzte) {
            return Ok(());
        }
        let (start, mut ruhe) = (Instant::now(), Instant::now());
        loop {
            std::thread::sleep(Duration::from_millis(50));
            if self.control.stop.load(Ordering::SeqCst) {
                return Err(GESTOPPT.into());
            }
            let p = crate::computer::zeiger_roh();
            if hand::maus_in_bewegung(letzte, p) {
                ruhe = Instant::now();
            }
            letzte = p;
            if ruhe.elapsed() > Duration::from_millis(300) {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(4) {
                return Err("Er bewegt gerade selbst die Maus, darum hast du DIESEN Schritt noch nicht gemacht. Das ist KEIN Stopp und kein Fehler von ihm:                     Warte kurz (pc_warten mit 2 Sekunden) und mach dann denselben Schritt einfach nochmal. Frag ihn nicht, ob du es nochmal versuchen sollst."
                    .into());
            }
        }
    }

    fn bild_groesse(&self) -> (u32, u32) {
        match self.control.execute("groesse", &json!({})) {
            Ok(ComputerOutput::Text(t)) => groesse_lesen(&t).unwrap_or((1024, 576)),
            _ => (1024, 576),
        }
    }

    /// Das vordere Fenster (nicht Nova selbst): Titel, Programm, Bildschirm-Nummer.
    fn vorne(&self) -> Option<desktop::WindowInfo> {
        let nova = self.control.nova_window();
        desktop::imp::windows(&desktop::monitors()).into_iter().find(|w| w.foreground && w.id != nova)
    }

    /// Auf welchem Bildschirm arbeitet Nova? Sein Wunsch, sonst der mit dem vorderen Fenster.
    fn bildschirm(&self, wunsch: Option<usize>) {
        let nr = wunsch.or_else(|| self.vorne().map(|w| w.monitor).filter(|m| *m >= 1));
        if let Some(nr) = nr {
            self.control.monitor.store(nr, Ordering::SeqCst);
        }
    }

    /// Markiert eine Stelle (0–1000 im Bild) mit einem Ring auf seinem Bildschirm. Das Fenster dafür ist durchsichtig,
    /// lässt Klicks durch und taucht in Bildschirmfotos nicht auf.
    fn zeigen(self: &Arc<Self>, x: f64, y: f64, text: &str, striche: &[Vec<[f64; 2]>]) {
        use tauri::{Emitter, Manager};
        let mons = desktop::monitors();
        let Some(m) = mons.get(desktop::selected_index(&mons, self.control.monitor.load(Ordering::SeqCst))) else { return };
        let Some(w) = self.control.app.get_webview_window("zeiger") else { return };
        let _ = w.set_position(tauri::PhysicalPosition::new(m.x, m.y));
        let _ = w.set_size(tauri::PhysicalSize::new(m.width, m.height));
        let _ = w.set_ignore_cursor_events(true);
        let _ = w.show();
        let _ = w.emit("zeiger", json!({"x": x, "y": y, "text": text, "striche": striche}));
        let nr = self.zeiger_nr.fetch_add(1, Ordering::SeqCst) + 1;
        let gemalt = !striche.is_empty();
        let ich = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(if gemalt { 20 } else { 8 }));
            if ich.zeiger_nr.load(Ordering::SeqCst) == nr {
                if let Some(w) = ich.control.app.get_webview_window("zeiger") {
                    let _ = w.hide();
                }
            }
        });
    }

    /// Wartet, bis ein anderes Fenster vorne ist als `davor` (z. B. das gerade gestartete Programm). true = ist da.
    fn warte_auf_fenster(&self, davor: Option<isize>, hoechstens_ms: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(hoechstens_ms) {
            std::thread::sleep(Duration::from_millis(70));
            if self.control.stop.load(Ordering::SeqCst) {
                return false;
            }
            let jetzt = self.vorne().map(|w| w.id);
            if jetzt.is_some() && jetzt != davor {
                // dem Fenster einen Moment zum Aufbauen geben
                std::thread::sleep(Duration::from_millis(350));
                return true;
            }
        }
        false
    }

    /// Programm öffnen – oder, wenn es schon läuft, DIESES Fenster nach vorne holen (kein zweites Paint auf einem
    /// anderen Bildschirm, in dem Nova dann zeichnet, während er auf das erste schaut).
    fn oeffnen(&self, n: &str, apps: &std::collections::BTreeMap<String, String>) -> Result<String, String> {
        if let Some(w) = desktop::schon_offen(n, self.control.nova_window()) {
            desktop::imp::activate(w.id).map_err(|e| e.to_string())?;
            std::thread::sleep(Duration::from_millis(250));
            return Ok(format!("{} war schon offen und ist jetzt vorne (Bildschirm {}).", w.app, w.monitor));
        }
        let davor = self.vorne().map(|w| w.id);
        let name = crate::schnell::oeffnen(apps, n)?;
        // Nicht blind warten: weiter, sobald das neue Fenster vorne ist (höchstens 3 Sekunden)
        Ok(if self.warte_auf_fenster(davor, 3000) {
            format!("{name} ist offen.")
        } else if let Ok(w) = desktop::fenster_suchen(n, self.control.nova_window()) {
            // Lief schon und kam nicht von selbst nach vorne: Fenster holen
            let _ = desktop::imp::activate(w.id);
            std::thread::sleep(Duration::from_millis(200));
            format!("{name} war schon offen und ist jetzt vorne.")
        } else {
            format!("{name} wurde gestartet, ist aber noch nicht vorne zu sehen (lädt vielleicht noch: schau nochmal).")
        })
    }

    fn url_oeffnen(&self, u: &str) -> Result<String, String> {
        let davor = self.vorne().map(|w| (w.id, w.title));
        open::that_detached(u).map_err(|e| format!("Konnte die Seite nicht öffnen: {e}"))?;
        // Der Browser ist oft schon vorne: Dann ändert sich nur der Titel
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(2500) {
            std::thread::sleep(Duration::from_millis(80));
            if self.vorne().map(|w| (w.id, w.title)) != davor && start.elapsed() > Duration::from_millis(250) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(350));
        Ok("Die Seite geht im Browser auf.".to_string())
    }

    fn liste_merken(&self, w: &desktop::WindowInfo, bild: Option<(i32, i32, u32, u32)>, elemente: Vec<crate::hintergrund::Element>) {
        let (l, o, r, u) = w.rect;
        let bild = bild.unwrap_or((l, o, (r - l).max(1) as u32, (u - o).max(1) as u32));
        *sperre(&self.gemerkt) = Some(Gemerkt { fenster: w.id, rect: w.rect, bild, elemente });
    }

    /// Das gemeinte Element in der gemerkten Liste: (Mitte x, Mitte y, Name). Nur wenn die Liste noch zu diesem
    /// Fenster an dieser Stelle gehört und das Element im gezeigten Bild lag (also sichtbar ist).
    fn aus_liste(&self, w: &desktop::WindowInfo, ziel: &str, feld: bool) -> Option<(i32, i32, String)> {
        let g = sperre(&self.gemerkt);
        let g = g.as_ref().filter(|g| g.fenster == w.id && g.rect == w.rect)?;
        let waehle = |nur_feld: bool| {
            let namen: Vec<(usize, &str)> = g
                .elemente
                .iter()
                .filter(|e| !nur_feld || matches!(e.art.as_str(), "Edit" | "ComboBox" | "Document"))
                .map(|e| (e.nr, e.name.as_str()))
                .collect();
            hand::element_waehlen(ziel, &namen).map(|i| namen[i].0)
        };
        // Soll Text hinein, gewinnt ein Eingabefeld mit diesem Namen vor einem gleichnamigen Knopf
        let nr = if feld { waehle(true).or_else(|| waehle(false)) } else { waehle(false) }?;
        let e = g.elemente.iter().find(|e| e.nr == nr)?;
        let (mx, my) = ((e.rect.0 + e.rect.2) / 2, (e.rect.1 + e.rect.3) / 2);
        hand::echt_ins_raster(mx, my, g.bild)?;
        Some((mx, my, if e.name.trim().is_empty() { format!("Nr. {}", e.nr) } else { e.name.clone() }))
    }

    /// Welches Element aus der gemerkten Liste liegt an diesem echten Bildschirm-Punkt? Nur wenn es einen kurzen,
    /// in der Liste eindeutigen Namen hat – dann lässt sich der Klick später über den Namen wiederholen.
    fn unter_punkt(&self, x: i32, y: i32) -> Option<String> {
        let w = self.vorne()?;
        let g = sperre(&self.gemerkt);
        let g = g.as_ref().filter(|g| g.fenster == w.id && g.rect == w.rect)?;
        let flaeche = |e: &crate::hintergrund::Element| (e.rect.2 - e.rect.0).max(0) as i64 * (e.rect.3 - e.rect.1).max(0) as i64;
        let e = g
            .elemente
            .iter()
            .filter(|e| x >= e.rect.0 && x < e.rect.2 && y >= e.rect.1 && y < e.rect.3 && flaeche(e) > 0)
            .filter(|e| !e.name.trim().is_empty() && e.name.chars().count() <= 40 && e.art != "Text")
            .min_by_key(|e| flaeche(e))?;
        let name = e.name.trim().to_lowercase();
        (g.elemente.iter().filter(|a| a.name.trim().to_lowercase() == name).count() == 1).then(|| e.name.trim().to_string())
    }

    /// Ein Bedienelement des vorderen Fensters drücken (und auf Wunsch Text hineinschreiben). Zuerst über die Liste,
    /// die das Modell gerade gesehen hat: echter Mausklick auf die Mitte – schnell, sichtbar, ohne neues Durchsuchen.
    /// Steht es dort nicht, wird die Liste frisch gelesen; `geduld_ms` lang wartet Nova, ob es noch auftaucht
    /// (z. B. ein Menü, das gerade erst aufgeht). Zuletzt der alte Weg über UI Automation.
    fn element_druecken(&self, element: &str, text: Option<&str>, geduld_ms: u64) -> Result<String, String> {
        let start = Instant::now();
        let mut frisch = false;
        loop {
            let w = self.vorne().ok_or("Vorne ist gerade kein Fenster, in dem ich etwas drücken könnte.")?;
            // Die gemerkte Liste ist ein bis zwei Sekunden alt: Nur klicken, wenn an der Stelle wirklich noch dieses
            // Element steht (eine Seite kann nachgeladen haben) – sonst erst frisch nachsehen.
            let treffer = self
                .aus_liste(&w, element, text.is_some())
                .filter(|(mx, my, name)| frisch || hand::noch_dasselbe(&crate::hintergrund::element_bei(*mx, *my), name));
            if let Some((mx, my, name)) = treffer {
                self.control.execute("left_click", &json!({"real": [mx, my]}))?;
                if !name.starts_with("Nr. ") {
                    *sperre(&self.gedrueckt) = Some(name.clone());
                }
                return Ok(match text {
                    Some(t) => {
                        self.control.execute("key", &json!({"text": "ctrl+a"}))?;
                        self.control.execute("type", &json!({"text": t}))?;
                        format!("„{name}“ angeklickt und den Text getippt.")
                    }
                    None => format!("„{name}“ angeklickt."),
                });
            }
            if self.control.stop.load(Ordering::SeqCst) {
                return Err(GESTOPPT.into());
            }
            if frisch && start.elapsed() >= Duration::from_millis(geduld_ms) {
                break;
            }
            if frisch {
                std::thread::sleep(Duration::from_millis(150));
            }
            let liste = crate::hintergrund::elemente_mit_lage(w.id, 400);
            self.liste_merken(&w, None, liste);
            frisch = true;
        }
        // Der gründliche Weg: das ganze Fenster durchsuchen und „unsichtbar“ drücken (findet auch Weggescrolltes)
        let w = self.vorne().ok_or("Vorne ist gerade kein Fenster, in dem ich etwas drücken könnte.")?;
        crate::leerlauf::eigene_eingabe(true);
        let r = crate::hintergrund::bedienen(&w.title, element, if text.is_some() { "text" } else { "klicken" }, text.unwrap_or(""));
        crate::leerlauf::eigene_eingabe(false);
        match r {
            Ok(t) => Ok(t),
            Err(e) => match crate::hintergrund::element_mitte(&w.title, element) {
                Ok((mx, my)) => {
                    self.control.execute("left_click", &json!({"real": [mx, my]}))?;
                    if let Some(t) = text {
                        self.control.execute("key", &json!({"text": "ctrl+a"}))?;
                        self.control.execute("type", &json!({"text": t}))?;
                        Ok(format!("„{element}“ mit der Maus angeklickt und den Text getippt."))
                    } else {
                        Ok(format!("„{element}“ mit der Maus angeklickt."))
                    }
                }
                Err(_) => Err(e),
            },
        }
    }

    fn beginnen(self: &Arc<Self>) -> Result<(), String> {
        self.zuletzt.store(self.jetzt(), Ordering::SeqCst);
        if self.sitzung.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        if self.control.active.load(Ordering::SeqCst) {
            self.sitzung.store(false, Ordering::SeqCst);
            return Err("Nova arbeitet gerade schon mit Maus und Tastatur an einem anderen Auftrag. Warte, bis der fertig ist.".into());
        }
        self.control.leicht_beginnen();
        let ich = self.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(400));
            let still = ich.jetzt().saturating_sub(ich.zuletzt.load(Ordering::SeqCst)) > RUHE.as_millis() as u64;
            if still || ich.control.stop.load(Ordering::SeqCst) || !ich.sitzung.load(Ordering::SeqCst) {
                ich.beenden();
                break;
            }
        });
        Ok(())
    }

    fn beenden(&self) {
        if self.sitzung.swap(false, Ordering::SeqCst) {
            self.control.leicht_beenden();
        }
    }

    /// Ein Schritt. Gibt `{text, bild, breite, hoehe}` zurück (bild = JPEG base64 oder leer).
    pub fn schritt(self: &Arc<Self>, name: &str, args: &Value, apps: &std::collections::BTreeMap<String, String>, geheim: &[String]) -> Result<Value, String> {
        self.arbeitet.store(true, Ordering::SeqCst);
        let r = self.schritt_innen(name, args, apps, geheim);
        if let Ok(v) = &r {
            self.letztes_bild.store(fingerabdruck(v["bild"].as_str().unwrap_or("")), Ordering::SeqCst);
            self.letztes_genau.store(genau(v["bild"].as_str().unwrap_or("")), Ordering::SeqCst);
        }
        self.arbeitet.store(false, Ordering::SeqCst);
        r
    }

    /// Ein Zwischenbild für das Live-Gespräch: derselbe Ausschnitt wie beim letzten Schritt, damit die Koordinaten
    /// weiter stimmen. Leer, wenn gerade ein Schritt läuft oder sich seit dem letzten Bild nichts geändert hat.
    pub fn blick(&self) -> String {
        if self.arbeitet.load(Ordering::SeqCst) || self.control.stop.load(Ordering::SeqCst) || nova_core::wache::wache().is_lockdown() {
            return String::new();
        }
        let Ok(ComputerOutput::Image { data_b64, .. }) = self.control.execute("screenshot", &json!({})) else { return String::new() };
        let f = fingerabdruck(&data_b64);
        if self.arbeitet.load(Ordering::SeqCst) || self.letztes_bild.swap(f, Ordering::SeqCst) == f {
            return String::new();
        }
        self.letztes_genau.store(genau(&data_b64), Ordering::SeqCst);
        data_b64
    }

    /// Vor einem endgültigen Klick (löschen, kaufen, abschicken) kurz innehalten und ihm einblenden, was gleich
    /// passiert. Esc oder Stopp in dieser Zeit bricht ab.
    fn bedenkzeit(self: &Arc<Self>, was: &str, name: &str, wo: Option<(f64, f64)>) -> Result<(), String> {
        let (x, y) = wo.unwrap_or((500.0, 110.0));
        let kurz: String = name.chars().take(28).collect();
        self.zeigen(x, y, &format!("Nova {was} gleich: „{kurz}“ – Esc bricht ab"), &[]);
        crate::schnell::protokoll("werkzeug", &format!("Hand: hält kurz inne vor „{kurz}“ ({was})"));
        let start = Instant::now();
        while start.elapsed() < BEDENKZEIT {
            std::thread::sleep(Duration::from_millis(50));
            if self.control.stop.load(Ordering::SeqCst) {
                self.losgelassen.store(true, Ordering::SeqCst);
                return Err(GESTOPPT.into());
            }
        }
        if let Some(w) = {
            use tauri::Manager;
            self.control.app.get_webview_window("zeiger")
        } {
            let _ = w.hide();
        }
        Ok(())
    }

    /// Tut dieser Schritt etwas Endgültiges? → (Tätigkeit, Beschriftung, Stelle 0–1000 auf dem Bildschirm)
    fn endgueltig(&self, s: &Schritt, bild: (u32, u32), bereich: (i32, i32, u32, u32), schirm: (i32, i32, u32, u32)) -> Option<(&'static str, String, Option<(f64, f64)>)> {
        match s {
            Schritt::Element { element, .. } => {
                let name = if element.trim().chars().all(|c| c.is_ascii_digit()) {
                    let nr: usize = element.trim().parse().ok()?;
                    let w = self.vorne()?;
                    match self.aus_liste(&w, element, false) {
                        Some((_, _, name)) => name,
                        None => crate::hintergrund::elemente_mit_lage(w.id, 300).into_iter().find(|e| e.nr == nr)?.name,
                    }
                } else {
                    element.clone()
                };
                hand::heikel(&name).map(|was| (was, name, None))
            }
            Schritt::Treiber { aktion, input } if matches!(*aktion, "left_click" | "double_click") => {
                let c = input.get("coordinate")?.as_array()?;
                let (px, py) = (c.first()?.as_f64()?, c.get(1)?.as_f64()?);
                let (ex, ey) = hand::bild_auf_echt((px, py), bild.0, bild.1, bereich);
                let name = crate::hintergrund::element_bei(ex, ey);
                let wo = ((ex - schirm.0) as f64 / schirm.2.max(1) as f64 * 1000.0, (ey - schirm.1) as f64 / schirm.3.max(1) as f64 * 1000.0);
                hand::heikel(&name).map(|was| (was, name, Some(wo)))
            }
            Schritt::Treiber { aktion: "key", input } => {
                let t = input.get("text")?.as_str()?;
                hand::heikle_taste(t).then(|| ("löscht", format!("Taste {t}"), None))
            }
            Schritt::Folge(liste) => liste.iter().find_map(|s| self.endgueltig(s, bild, bereich, schirm)),
            _ => None,
        }
    }

    fn schritt_innen(self: &Arc<Self>, name: &str, args: &Value, apps: &std::collections::BTreeMap<String, String>, geheim: &[String]) -> Result<Value, String> {
        if nova_core::wache::wache().is_lockdown() {
            return Err("Nova ist gerade gesperrt (Sicherheit). Erst entsperren.".into());
        }
        if self.control.stop.load(Ordering::SeqCst) && !self.losgelassen.swap(true, Ordering::SeqCst) {
            self.gestoppt_am.store(self.jetzt(), Ordering::SeqCst);
        }
        // Ein Stopp gilt für den laufenden Wunsch. Kommt lange danach wieder ein Schritt, ist das ein neuer Wunsch –
        // auch wenn die Meldung „er hat etwas Neues gesagt“ einmal verloren ging (sonst bliebe Nova für immer gesperrt).
        if self.losgelassen.load(Ordering::SeqCst) && self.jetzt().saturating_sub(self.gestoppt_am.load(Ordering::SeqCst)) > 20_000 {
            self.losgelassen.store(false, Ordering::SeqCst);
            self.control.stop.store(false, Ordering::SeqCst);
        }
        // Was das Modell zuletzt gesehen hat: Darauf beziehen sich seine Koordinaten
        let gesehen = self.control.ausschnitt_jetzt();
        // Erst der richtige Bildschirm, dann die Bildgröße dazu: Darauf beziehen sich die Klick-Koordinaten
        let vorher = self.control.monitor.load(Ordering::SeqCst);
        let gewaehlt = self.bildschirm_gewaehlt.load(Ordering::SeqCst);
        let frisch = gewaehlt > 0 && self.jetzt().saturating_sub(gewaehlt) < BILDSCHIRM_MERKEN.as_millis() as u64;
        if name == "pc_schauen" {
            // Zahl (1 = ganz links) oder Wort („zweit“, „haupt“, „hochformat“): Sein Zweitbildschirm ist oft nicht Nummer 2
            match hand::bildschirm_wunsch(args, &desktop::schirme()) {
                Some(nr) => {
                    self.bildschirm(Some(nr));
                    self.bildschirm_gewaehlt.store(self.jetzt().max(1), Ordering::SeqCst);
                }
                None if !frisch => self.bildschirm(None),
                None => {}
            }
        } else if !self.sitzung.load(Ordering::SeqCst) && !frisch {
            self.bildschirm(None);
        }
        if frisch && name != "pc_schauen" {
            // Er arbeitet weiter auf dem gewählten Bildschirm: die Wahl bleibt frisch
            self.bildschirm_gewaehlt.store(self.jetzt().max(1), Ordering::SeqCst);
        }
        let bildschirm_gewechselt = vorher != self.control.monitor.load(Ordering::SeqCst);
        let (b, h) = self.bild_groesse();
        let schritt = hand::plan(name, args, b, h, geheim)?;
        let greift = schritt.greift_ein();
        if greift && self.losgelassen.load(Ordering::SeqCst) {
            return Err(GESTOPPT.into());
        }
        if greift {
            self.warte_auf_ruhige_maus()?;
        }
        sperre(&self.budget).mehrere(greift, schritt.anzahl())?;
        *sperre(&self.gedrueckt) = None;
        if greift {
            let mons = desktop::monitors();
            let nr = desktop::selected_index(&mons, self.control.monitor.load(Ordering::SeqCst));
            if let Some(schirm) = mons.get(nr).map(|m| (m.x, m.y, m.width, m.height)) {
                if let Schritt::Treiber { aktion: "left_click", input } = &schritt {
                    let punkt = input.get("coordinate").and_then(Value::as_array).and_then(|c| Some((c.first()?.as_f64()?, c.get(1)?.as_f64()?)));
                    if let Some(p) = punkt {
                        let (ex, ey) = hand::bild_auf_echt(p, b, h, gesehen.unwrap_or(schirm));
                        *sperre(&self.gedrueckt) = self.unter_punkt(ex, ey);
                    }
                }
                if let Some((was, knopf, wo)) = self.endgueltig(&schritt, (b, h), gesehen.unwrap_or(schirm), schirm) {
                    self.bedenkzeit(was, &knopf, wo)?;
                    self.warte_auf_ruhige_maus()?;
                }
            }
        }
        if greift {
            self.beginnen()?;
        }
        let schirme = desktop::schirme();
        let hier = desktop::selected_index(&desktop::monitors(), self.control.monitor.load(Ordering::SeqCst)) + 1;
        let mut elemente = None;
        let ergebnis = match &schritt {
            Schritt::Oeffnen(n) => self.oeffnen(n, apps)?,
            Schritt::Url(u) => self.url_oeffnen(u)?,
            Schritt::Schauen { .. } => format!("Hier ist Bildschirm {hier}. {}", hand::bildschirme_text(&schirme)),
            Schritt::Zeigen { x, y, text, striche } => {
                // Die Markierung liegt über dem ganzen Bildschirm; das Modell meint Punkte in dem Bild, das es sah
                let mons = desktop::monitors();
                let schirm = mons.get(hier - 1).map(|m| (m.x, m.y, m.width, m.height)).unwrap_or((0, 0, 1920, 1080));
                let bild = gesehen.unwrap_or(schirm);
                let um = |p: [f64; 2]| if p[0] < 0.0 { p } else { hand::raster_auf_schirm(p, bild, schirm) };
                let [x, y] = um([*x, *y]);
                let striche: Vec<Vec<[f64; 2]>> = striche.iter().map(|s| s.iter().map(|p| um(*p)).collect()).collect();
                let (x, y, striche) = (&x, &y, &striche);
                self.zeigen(*x, *y, text, striche);
                if striche.is_empty() {
                    "Die Stelle ist auf seinem Bildschirm markiert (Ring). Du hast nichts angeklickt.".to_string()
                } else {
                    "Das ist jetzt über seinen Bildschirm gemalt (nur eine Einblendung, die nach 20 Sekunden verschwindet: nichts wurde angeklickt und in keinem Programm steht etwas).".to_string()
                }
            }
            Schritt::Fenster { fenster, aktion, bildschirm, bereich } => {
                let (satz, nr) = desktop::fenster_tun(fenster, aktion, bildschirm, bereich, self.control.nova_window())?;
                if nr >= 1 && *aktion != "minimieren" && !aktion.starts_with("schliessen") {
                    self.control.monitor.store(nr, Ordering::SeqCst);
                    self.bildschirm_gewaehlt.store(self.jetzt().max(1), Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(150));
                satz
            }
            Schritt::Folge(liste) => {
                let mut fertig = 0;
                let mut fehler = None;
                for (i, s) in liste.iter().enumerate() {
                    // Zwischen den Schritten: Hat er gestoppt oder selbst zur Maus gegriffen?
                    if self.control.stop.load(Ordering::SeqCst) {
                        self.losgelassen.store(true, Ordering::SeqCst);
                        fehler = Some("Er hat gestoppt.".to_string());
                        break;
                    }
                    if i > 0 {
                        if let Err(e) = self.warte_auf_ruhige_maus() {
                            fehler = Some(e);
                            break;
                        }
                    }
                    let (r, pause) = match s {
                        Schritt::Treiber { aktion, input } => (
                            match self.control.execute(aktion, input) {
                                Err(e) => Err(e),
                                Ok(ComputerOutput::Text(t)) if t == "NICHTS_ZU_SEHEN" => Err(LEERES_BLATT.to_string()),
                                Ok(_) => Ok(()),
                            },
                            if *aktion == "type" || *aktion == "key" { 70 } else { 110 },
                        ),
                        // Über den Namen: Nova wartet bis zu 1,5 Sekunden, ob das Element noch auftaucht
                        Schritt::Element { element, text } => (
                            self.element_druecken(element, text.as_deref(), 1500).map(|_| ()).map_err(|e| {
                                if e == GESTOPPT {
                                    e
                                } else {
                                    format!("„{element}“ meldet das vordere Fenster nicht als Knopf (oder noch nicht). {BILD_STATT_LISTE}")
                                }
                            }),
                            150,
                        ),
                        Schritt::Oeffnen(n) => (self.oeffnen(n, apps).map(|_| ()), 0),
                        Schritt::Url(u) => (self.url_oeffnen(u).map(|_| ()), 0),
                        _ => (Ok(()), 0),
                    };
                    if let Err(e) = r {
                        fehler = Some(format!("Schritt {} ging nicht: {e}", i + 1));
                        break;
                    }
                    fertig += 1;
                    self.zuletzt.store(self.jetzt(), Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(pause));
                }
                match fehler {
                    None => format!("Alle {fertig} Schritte sind ausgeführt. Prüf im Bild, ob es so aussieht wie gewollt."),
                    Some(e) => format!("NICHT FERTIG: Nur {fertig} von {} Schritten sind ausgeführt. Grund: {e}", liste.len()),
                }
            }
            Schritt::Element { element, text } => {
                let r = match self.element_druecken(element, text.as_deref(), 0) {
                    Ok(t) => t,
                    Err(e) if e == GESTOPPT => return Err(e),
                    // Nicht gefunden ist kein Abbruch: Das Modell bekommt gleich die frische Liste und das Bild dazu
                    Err(e) => format!("NICHT GEMACHT – am PC ist dadurch nichts passiert: {e} {BILD_STATT_LISTE}"),
                };
                std::thread::sleep(Duration::from_millis(110));
                r
            }
            Schritt::Treiber { aktion, input } => {
                let aus = self.control.execute(aktion, input)?;
                // Der Oberfläche einen Moment geben (Menü klappt auf, Seite reagiert), bevor das Foto entsteht
                std::thread::sleep(Duration::from_millis(if *aktion == "type" { 60 } else { 110 }));
                match *aktion {
                    "draw" if matches!(&aus, ComputerOutput::Text(t) if t == "NICHTS_ZU_SEHEN") => format!("NICHT FERTIG: {LEERES_BLATT}"),
                    "draw" => "Gezeichnet, und Nova hat nachgemessen: An der Stelle sind jetzt neue Striche auf dem Bildschirm. Schau im Bild, ob es so aussieht wie gewollt.".to_string(),
                    "wait" => "Gewartet.".to_string(),
                    _ => "Ausgeführt. Prüf im Bild, ob es gewirkt hat.".to_string(),
                }
            }
        };
        // Nach dem Öffnen kann das neue Fenster auf einem anderen Bildschirm liegen: dorthin mitgehen
        let oeffnet = |s: &Schritt| matches!(s, Schritt::Oeffnen(_) | Schritt::Url(_));
        if oeffnet(&schritt) || matches!(&schritt, Schritt::Folge(l) if l.iter().any(oeffnet)) {
            self.bildschirm(None);
        }
        let hier = desktop::selected_index(&desktop::monitors(), self.control.monitor.load(Ordering::SeqCst)) + 1;
        if greift {
            self.zuletzt.store(self.jetzt(), Ordering::SeqCst);
        }
        let _ = bildschirm_gewechselt;
        // Was bekommt das Modell jetzt zu sehen? Das vordere Fenster groß (mit etwas Rand) – außer er will den ganzen
        // Bildschirm sehen oder das Fenster füllt ihn ohnehin. Die nächsten Klick-Koordinaten gelten für dieses Bild.
        let mons = desktop::monitors();
        let schirm = mons.get(hier - 1).map(|m| (m.x, m.y, m.width, m.height));
        let fenster = self.vorne().filter(|w| w.monitor == hier && !w.minimized);
        let ganz = matches!(schritt, Schritt::Schauen { ganz: true, .. });
        let region = match (&fenster, schirm, ganz) {
            (Some(w), Some(s), false) => hand::ausschnitt(Some(w.rect), s),
            _ => None,
        };
        self.control.ausschnitt_setzen(region);
        let bild_rect = region.or(schirm);
        // Die Knöpfe und Felder des vorderen Fensters mit ihrer Lage im Bild: Damit trifft das Modell auch dann,
        // wenn es das Bild nur grob erkennt. Nicht nach reinem Tippen/Scrollen/Zeichnen (kostet jedes Mal etwas Zeit).
        let ausfuehrlich = matches!(schritt, Schritt::Schauen { elemente: true, .. });
        let ohne_liste = matches!(&schritt, Schritt::Zeigen { .. })
            || matches!(&schritt, Schritt::Treiber { aktion, .. } if matches!(*aktion, "type" | "wait" | "draw" | "scroll"));
        // Das Durchsuchen dauert bis zu 0,3 s: Es läuft GLEICHZEITIG mit dem Foto, nicht davor (spart pro Schritt Zeit).
        let liste_faden = match (&fenster, bild_rect, ohne_liste) {
            (Some(w), Some(_), false) => {
                let (id, grenze) = (w.id, if ausfuehrlich { 1500 } else { 300 });
                Some(std::thread::spawn(move || crate::hintergrund::elemente_mit_lage(id, grenze)))
            }
            _ => None,
        };
        // Welches Fenster ist vorne, und wie hängt das Bild damit zusammen?
        let vorne = match (&fenster, region) {
            (Some(w), Some(_)) => format!(
                "{} ({}) – das Bild zeigt NUR dieses Fenster, herangeholt; x und y (0–1000) gelten für dieses Bild. Den ganzen Bildschirm siehst du mit pc_schauen und ganz=true",
                w.title.chars().take(70).collect::<String>(),
                w.app
            ),
            (Some(w), None) => {
                let lage = mons
                    .get(hier - 1)
                    .and_then(|m| desktop::im_raster(w.rect, m))
                    .map(|(l, o, r, u)| format!(" – das Bild zeigt den ganzen Bildschirm, das Fenster liegt darin bei x {l}–{r}, y {o}–{u}"))
                    .unwrap_or_default();
                format!("{} ({}){lage}", w.title.chars().take(70).collect::<String>(), w.app)
            }
            _ => self.vorne().map(|w| format!("{} ({}) auf Bildschirm {}", w.title.chars().take(70).collect::<String>(), w.app, w.monitor)).unwrap_or_default(),
        };
        if liste_faden.is_some() {
            // der Oberfläche noch einen Moment geben (Menü klappt auf, Seite reagiert), bevor das Foto entsteht
            std::thread::sleep(Duration::from_millis(60));
        }
        let (bild, (b, h)) = match self.control.execute("screenshot", &json!({})) {
            Ok(ComputerOutput::Image { data_b64, .. }) => (data_b64, self.bild_groesse()),
            _ => (String::new(), (b, h)),
        };
        match (liste_faden, &fenster, bild_rect) {
            (Some(faden), Some(w), Some(bild_rect)) => {
                let liste = faden.join().unwrap_or_default();
                let zeilen = elemente_zeilen(&liste, bild_rect, if ausfuehrlich { 110 } else { 55 }, if ausfuehrlich { 5000 } else { 2400 });
                if !zeilen.is_empty() {
                    elemente = Some(zeilen);
                }
                self.liste_merken(w, Some(bild_rect), liste);
            }
            // Nach Tippen, Scrollen, Zeichnen stimmt die gemerkte Liste nicht mehr (nur Zeigen ändert nichts)
            _ if !matches!(&schritt, Schritt::Zeigen { .. }) => *sperre(&self.gemerkt) = None,
            _ => {}
        }
        let ergebnis = if schirme.len() > 1 && !matches!(schritt, Schritt::Schauen { .. }) { format!("{ergebnis} (Das ist auf Bildschirm {hier}.)") } else { ergebnis };
        // Nachprüfen: Ist das neue Bild Pixel für Pixel dasselbe wie das, das das Modell vorher sah? Dann hat die Aktion
        // sichtbar nichts bewirkt – das soll es wissen, bevor es „erledigt“ sagt.
        let vorher = self.letztes_genau.load(Ordering::SeqCst);
        let ergebnis = if soll_sichtbar_wirken(&schritt) && vorher != 0 && !bild.is_empty() && genau(&bild) == vorher && !nova_core::nachpruefen::hat_urteil(&ergebnis) {
            crate::schnell::protokoll("info", &format!("Nachprüfung: {name} hat am Bildschirm nichts verändert"));
            format!(
                "NICHT GESCHAFFT (nachgesehen): Das Bild ist Pixel für Pixel genau wie vorher – das hat sichtbar nichts bewirkt. \
                 Sag nicht „erledigt“: nimm einen anderen Weg (pc_element mit Namen, andere Stelle) oder sag ehrlich, dass es nicht geht. ({ergebnis})"
            )
        } else {
            ergebnis
        };
        Ok(json!({
            "text": hand::rueckmeldung(&ergebnis, &vorne, elemente.as_deref(), !bild.is_empty()),
            "gedrueckt": sperre(&self.gedrueckt).take(),
            "bild": bild,
            "breite": b,
            "hoehe": h,
        }))
    }
}

/// Ein Schritt aus dem Live-Gespräch (pc_oeffnen, pc_klick, pc_tippen …).
#[tauri::command]
pub async fn hand(state: State<'_, AppState>, name: String, args: Value) -> Result<Value, String> {
    let h = state.hand.clone();
    let s = state.settings();
    let (apps, geheim) = (s.apps.clone(), s.secret_values());
    h.control.tempo.store(hand::tempo_stufe(&s.hand_tempo), Ordering::SeqCst);
    let kurz = format!("{name} {}", args.to_string().chars().take(120).collect::<String>());
    let start = Instant::now();
    let r = tokio::task::spawn_blocking(move || h.schritt(&name, &args, &apps, &geheim)).await.map_err(|e| e.to_string())?;
    let ms = start.elapsed().as_millis();
    match &r {
        Ok(_) => crate::schnell::protokoll("werkzeug", &format!("Hand: {kurz} · {ms} ms")),
        Err(e) => crate::schnell::protokoll("blockiert", &format!("Hand: {kurz} → {e}")),
    }
    r
}

/// Ein Weg hat geklappt: merken, damit Nova ihn beim nächsten Mal in einem Zug abfährt. true = gemerkt.
#[tauri::command]
pub fn weg_merken(state: State<'_, AppState>, wunsch: String, schritte: Vec<Value>) -> Result<bool, String> {
    let geheim = state.settings().secret_values();
    let jetzt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let neu = nova_core::wege::merken(&state.data_dir, &wunsch, &schritte, &geheim, jetzt)?;
    if neu {
        crate::schnell::protokoll("gelernt", &format!("Weg gemerkt: „{}“ ({} Schritte) – beim nächsten Mal in einem Zug", wunsch.chars().take(80).collect::<String>(), schritte.len()));
    }
    Ok(neu)
}

/// Die gelernten Wege als Text für das Live-Modell (leer, wenn es noch keine gibt).
#[tauri::command]
pub fn wege_text(state: State<'_, AppState>) -> String {
    nova_core::wege::als_text(&nova_core::wege::laden(&state.data_dir), 2600)
}

#[tauri::command]
pub fn wege_anzahl(state: State<'_, AppState>) -> usize {
    nova_core::wege::laden(&state.data_dir).len()
}

#[tauri::command]
pub fn wege_vergessen(state: State<'_, AppState>) -> usize {
    let n = nova_core::wege::vergessen(&state.data_dir);
    crate::schnell::protokoll("gelernt", &format!("{n} gelernte Wege vergessen"));
    n
}

/// Ein Zwischenbild, solange Nova mit ihm am PC arbeitet (höchstens eines pro Sekunde, nur wenn sich etwas geändert hat).
#[tauri::command]
pub async fn hand_blick(state: State<'_, AppState>) -> Result<String, String> {
    let h = state.hand.clone();
    tokio::task::spawn_blocking(move || h.blick()).await.map_err(|e| e.to_string())
}

/// Ein Fenster ohne Maus bewegen, direkt aus einem gesprochenen Satz („zieh Spotify auf den Hauptbildschirm“).
/// `aktion`: verschieben (Standard), maximieren, minimieren, schliessen, vorne.
#[tauri::command]
pub async fn fenster_setzen(state: State<'_, AppState>, fenster: String, bildschirm: String, aktion: Option<String>) -> Result<String, String> {
    if nova_core::wache::wache().is_lockdown() {
        return Err("Nova ist gerade gesperrt (Sicherheit). Erst entsperren.".into());
    }
    let nova = state.hand.control.nova_window();
    let aktion = aktion.unwrap_or_else(|| "verschieben".into());
    let kurz = format!("{aktion} „{fenster}“ → {bildschirm}");
    let r = tokio::task::spawn_blocking(move || desktop::fenster_tun(&fenster, &aktion, &bildschirm, "", nova).map(|(satz, _)| satz))
        .await
        .map_err(|e| e.to_string())?;
    match &r {
        Ok(t) => crate::schnell::protokoll("werkzeug", &format!("Fenster: {kurz} → {t}")),
        Err(e) => crate::schnell::protokoll("blockiert", &format!("Fenster: {kurz} → {e}")),
    }
    r
}

/// Er hat einen neuen Wunsch gesagt.
#[tauri::command]
pub fn hand_neu(state: State<'_, AppState>) {
    state.hand.neu(state.busy.load(Ordering::SeqCst));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gleiche_bilder_haben_denselben_fingerabdruck() {
        let a = "QUJD".repeat(5000);
        let mut b = a.clone();
        b.replace_range(8192..8196, "WFla");
        assert_eq!(fingerabdruck(&a), fingerabdruck(&a.clone()));
        assert_ne!(fingerabdruck(&a), fingerabdruck(&b));
        assert_ne!(fingerabdruck(&a), fingerabdruck(""));
    }

    #[test]
    fn treiber_antworten_lesen() {
        assert_eq!(groesse_lesen("1024x576"), Some((1024, 576)));
        assert_eq!(groesse_lesen("kaputt"), None);
    }

    #[test]
    fn elementliste_nennt_die_lage_im_bild() {
        use crate::hintergrund::Element;
        let e = |nr, art: &str, name: &str, rect| Element { nr, art: art.into(), name: name.into(), rect };
        let liste = vec![
            e(1, "Text", "Willkommen", (800, 300, 1000, 330)),
            e(2, "Button", "Bibliothek", (900, 280, 1000, 320)),
            e(3, "Edit", "Suchen", (1100, 400, 1500, 440)),
            e(4, "Button", "Außerhalb", (10, 10, 60, 40)),
        ];
        // Bild = Ausschnitt 760,260 mit 980x780
        let t = elemente_zeilen(&liste, (760, 260, 980, 780), 50, 2000);
        assert_eq!(t, "[2] Knopf „Bibliothek“ (194, 51)\n[3] Feld „Suchen“ (551, 205)\n[1] Text „Willkommen“ (143, 71)");
        assert_eq!(elemente_zeilen(&liste, (760, 260, 980, 780), 1, 2000), "[2] Knopf „Bibliothek“ (194, 51)");
        assert_eq!(elemente_zeilen(&[], (0, 0, 100, 100), 10, 100), "");
    }
}
