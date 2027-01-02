//! Im Hintergrund steuern, ohne dir die Maus wegzunehmen.
//!
//! Es gibt nur eine Maus. Zockst du (Vollbild-Spiel oder randloses Fenster vorne), nimmt Nova sie nicht: Die
//! Bildschirmsteuerung mit Maus/Tastatur ist dann gesperrt. Stattdessen bedient Nova Programme über Windows
//! UI Automation – derselbe Weg, den Bildschirmleser nutzen: Knöpfe „drücken“, Text in Felder setzen, Häkchen
//! setzen, Menüs aufklappen. Das passiert direkt im Programm, ohne Mauszeiger und ohne dass das Fenster nach vorne
//! kommt; dein Spiel behält Fokus, Maus und Tastatur. Was am PC so nicht geht, kann Nova ans Handy geben
//! (`handy_steuern`) oder dich fragen, ob er kurz die Maus haben darf (`maus_erlauben`).

use nova_core::tools::{arg_i64, arg_str, tool, Plugin, ToolError};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};

/// Bis wann (Unix-Sekunden) er Nova die Maus ausdrücklich erlaubt hat.
static MOUSE_OK_UNTIL: AtomicI64 = AtomicI64::new(0);

pub const BLOCKED: &str = "Gesperrt: Er zockt gerade (Spiel im Vollbild vorne), Maus und Tastatur gehören ihm. \
    Nimm die Hintergrund-Werkzeuge (fenster_elemente + element_bedienen, fenster_tippen), schreib in den Stream-Chat mit \
    stream_chat_schreiben, gib Handy-Sachen ans Handy (handy_steuern) oder frag ihn, ob du kurz die Maus haben darfst (dann maus_erlauben).";

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Maus/Tastatur gerade tabu? (Er zockt und hat es nicht erlaubt)
pub fn mouse_blocked() -> bool {
    now() >= MOUSE_OK_UNTIL.load(Ordering::SeqCst) && imp::gaming().is_some()
}

pub struct HintergrundPlugin;

impl Plugin for HintergrundPlugin {
    fn name(&self) -> &str {
        "hintergrund"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "fenster_elemente",
                "Liest die Bedienelemente eines Programmfensters (Knöpfe, Felder, Listen, Menüs) über Windows UI Automation – \
                 ohne Maus, ohne das Fenster nach vorne zu holen, auch wenn er gerade zockt. Liefert nummerierte Elemente \
                 für element_bedienen. Ohne fenster: Liste der offenen Fenster.",
                json!({"fenster": {"type": "string", "description": "Teil des Fenstertitels oder Programmname, z. B. Spotify, Discord, Explorer"}}),
                &[],
            ),
            tool(
                "element_bedienen",
                "Bedient ein Element in einem Fenster im Hintergrund (kein Mauszeiger, kein Fokuswechsel): klicken \
                 (drücken/auswählen/umschalten/aufklappen) oder text (Text ins Feld setzen).",
                json!({
                    "fenster": {"type": "string"},
                    "element": {"type": "string", "description": "Nummer aus fenster_elemente oder Beschriftung"},
                    "aktion": {"type": "string", "description": "klicken | text | aufklappen | zuklappen"},
                    "text": {"type": "string", "description": "bei aktion text"}
                }),
                &["fenster", "element"],
            ),
            tool(
                "fenster_tippen",
                "Schickt Tastendrücke direkt an ein Hintergrund-Fenster (ohne es nach vorne zu holen). Klappt bei vielen \
                 klassischen Programmen, nicht bei allen. text = Zeichen tippen, taste = enter/tab/escape/space/hoch/runter/links/rechts.",
                json!({"fenster": {"type": "string"}, "text": {"type": "string"}, "taste": {"type": "string"}}),
                &["fenster"],
            ),
            tool(
                "maus_erlauben",
                "Nur wenn er es ausdrücklich erlaubt („nimm ruhig die Maus“): gibt dir Maus und Tastatur, obwohl er zockt. \
                 Die Erlaubnis gilt lange (Standard 2 Stunden, oder bis_widerruf), danach fragst du NICHT nochmal. \
                 Sagt er „lass die Maus“ / „Maus wieder sperren“: maus_sperren.",
                json!({"minuten": {"type": "integer", "description": "Standard 120"}, "bis_widerruf": {"type": "boolean"}}),
                &[],
            ),
            tool("maus_sperren", "Nimmt die Maus-Erlaubnis zurück (er will die Maus wieder für sich).", json!({}), &[]),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        match tool {
            "maus_erlauben" => {
                if args["bis_widerruf"].as_bool() == Some(true) {
                    MOUSE_OK_UNTIL.store(i64::MAX, Ordering::SeqCst);
                    return Ok("Maus und Tastatur sind frei, bis er es zurücknimmt. Nicht nochmal fragen.".into());
                }
                let min = arg_i64(args, "minuten").unwrap_or(120).clamp(1, 720);
                MOUSE_OK_UNTIL.store(now() + min * 60, Ordering::SeqCst);
                Ok(format!("Maus und Tastatur sind für {min} Minuten frei. In der Zeit nicht nochmal fragen."))
            }
            "maus_sperren" => {
                MOUSE_OK_UNTIL.store(0, Ordering::SeqCst);
                Ok("Maus und Tastatur gehören wieder ihm, solange er zockt.".into())
            }
            "fenster_elemente" => {
                let w = arg_str(args, "fenster").unwrap_or("").to_string();
                in_com_thread(move || imp::elements(&w))
            }
            "element_bedienen" => {
                let w = arg_str(args, "fenster").ok_or_else(|| ToolError::new("fenster fehlt"))?.to_string();
                let e = arg_str(args, "element").ok_or_else(|| ToolError::new("element fehlt"))?.to_string();
                let a = arg_str(args, "aktion").unwrap_or("klicken").to_lowercase();
                let t = arg_str(args, "text").unwrap_or("").to_string();
                in_com_thread(move || imp::operate(&w, &e, &a, &t))
            }
            "fenster_tippen" => {
                let w = arg_str(args, "fenster").ok_or_else(|| ToolError::new("fenster fehlt"))?.to_string();
                let t = arg_str(args, "text").unwrap_or("").to_string();
                let k = arg_str(args, "taste").unwrap_or("").to_string();
                in_com_thread(move || imp::post_keys(&w, &t, &k))
            }
            _ => Err(ToolError::new("Unbekanntes Werkzeug")),
        }
    }

    fn context(&self) -> String {
        match imp::gaming() {
            Some(game) if now() >= MOUSE_OK_UNTIL.load(Ordering::SeqCst) => format!(
                "Er zockt gerade ({game} im Vollbild). Maus und Tastatur NICHT nehmen (computer ist gesperrt). Am PC: \
                 fenster_elemente/element_bedienen/fenster_tippen (im Hintergrund). Schreiben ohne Maus: Stream-Chat \
                 (Twitch/YouTube, auch Citrus-Bot-Befehle) mit stream_chat_schreiben; Discord-Server-Kanal mit dem Nova-Bot; \
                 Discord als er: erst fenster_tippen an Discord (Text, dann taste enter) und mit fenster_elemente prüfen, \
                 klappt das nicht, handy_steuern (Discord-App am Handy). Erst wenn beides nicht geht, nach der Maus fragen. \
                 Lesen ohne Fokuswechsel: fenster_elemente (auch offene Browser-Tabs, z. B. CitrusTools), kein neuer Tab. \
                 Unsicher beim Text oder er will nur wählen: Nachrichten als Knöpfe zeigen (anzeigen mit knoepfe), auf \
                 seinen Klick genau diesen Text mit fenster_tippen abschicken. Nicht aufs Handy wechseln, wenn er es nicht will."
            ),
            Some(game) => format!(
                "Er zockt gerade ({game}), hat dir Maus und Tastatur aber schon erlaubt: benutze sie, ohne nochmal zu fragen."
            ),
            _ => String::new(),
        }
    }
}

/// Ein Bedienelement mit seiner Lage auf dem Schreibtisch (echte Punkte: links, oben, rechts, unten).
#[derive(Debug, Clone)]
pub struct Element {
    pub nr: usize,
    pub art: String,
    pub name: String,
    pub rect: (i32, i32, i32, i32),
}

/// Die Bedienelemente eines Fensters mit ihrer Lage – damit das Live-Modell auch ohne scharfes Auge genau trifft.
/// Hört nach `grenze_ms` auf zu suchen (große Fenster haben tausende Elemente); die Nummern passen zu `elemente_von`.
pub fn elemente_mit_lage(fenster_id: isize, grenze_ms: u64) -> Vec<Element> {
    std::thread::spawn(move || imp::elements_lage(fenster_id, grenze_ms)).join().unwrap_or_default()
}

/// Die Mitte eines Elements (Nummer oder Beschriftung) als echter Bildschirm-Punkt – für einen echten Mausklick,
/// wenn es sich nicht im Hintergrund drücken lässt.
pub fn element_mitte(fenster: &str, element: &str) -> Result<(i32, i32), String> {
    let (w, e) = (fenster.to_string(), element.to_string());
    std::thread::spawn(move || imp::element_centre(&w, &e)).join().map_err(|_| "UI Automation ist abgestürzt".to_string())?
}

/// Die Beschriftung des Bedienelements an einem echten Bildschirm-Punkt (leer, wenn dort nichts Lesbares ist).
pub fn element_bei(x: i32, y: i32) -> String {
    std::thread::spawn(move || imp::element_at(x, y)).join().unwrap_or_default()
}

/// Kurzer deutscher Name für die Art eines Elements.
pub fn art_kurz(art: &str) -> &str {
    match art {
        "Button" | "SplitButton" => "Knopf",
        "Edit" => "Feld",
        "MenuItem" | "Menu" | "MenuBar" => "Menü",
        "TabItem" => "Reiter",
        "ListItem" | "TreeItem" | "DataItem" => "Eintrag",
        "Hyperlink" => "Link",
        "CheckBox" => "Haken",
        "ComboBox" => "Auswahl",
        "RadioButton" => "Wahl",
        "Slider" => "Regler",
        "Image" => "Bild",
        "Text" => "Text",
        "Document" => "Seite",
        "Pane" | "Group" | "Custom" => "Bereich",
        "Window" => "Fenster",
        andere => andere,
    }
}

/// Ein Element eines Fensters über Nummer oder Beschriftung drücken oder Text hineinsetzen.
pub fn bedienen(fenster: &str, element: &str, aktion: &str, text: &str) -> Result<String, String> {
    let (w, e, a, t) = (fenster.to_string(), element.to_string(), aktion.to_string(), text.to_string());
    in_com_thread(move || imp::operate(&w, &e, &a, &t)).map_err(|e| e.0)
}

/// Sucht in diesen Fenstern einen Knopf aus und drückt ihn, ohne Maus und ohne das Fenster nach vorne zu holen.
/// `wahl` bekommt die Beschriftungen aller Knöpfe und nennt den richtigen (oder None: dann wird weitergesucht, bis
/// `grenze_ms` um ist – Treffer und Rückfragen brauchen einen Moment). Gibt die Beschriftung des gedrückten zurück.
pub fn knopf_waehlen(fenster: Vec<isize>, grenze_ms: u64, wahl: impl Fn(&[String]) -> Option<usize> + Send + 'static) -> Result<String, String> {
    std::thread::spawn(move || imp::press_chosen(&fenster, grenze_ms, &wahl)).join().map_err(|_| "UI Automation ist abgestürzt".to_string())?
}

/// Die Beschriftungen aller Knöpfe in diesen Fenstern (zum Nachsehen, ob ein Programm gerade etwas fragt).
pub fn knopf_namen(fenster: Vec<isize>) -> Vec<String> {
    std::thread::spawn(move || imp::button_names(&fenster)).join().unwrap_or_default()
}

/// UI Automation braucht COM; jede Anfrage in einem eigenen kurzen Thread (stört Tokio und das Fenster nicht).
fn in_com_thread(f: impl FnOnce() -> Result<String, String> + Send + 'static) -> Result<String, ToolError> {
    std::thread::spawn(f).join().map_err(|_| ToolError::new("UI Automation ist abgestürzt"))?.map_err(ToolError::new)
}

#[cfg(windows)]
mod imp {
    use crate::desktop;
    use uiautomation::controls::ControlType;
    use uiautomation::patterns::{
        UIExpandCollapsePattern, UIInvokePattern, UILegacyIAccessiblePattern, UISelectionItemPattern, UITogglePattern,
        UIValuePattern,
    };
    use uiautomation::types::Handle;
    use uiautomation::{UIAutomation, UIElement};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsZoomed, PostMessageW, GWL_STYLE, WM_CHAR, WM_KEYDOWN,
        WM_KEYUP, WS_CAPTION,
    };

    const MAX_ELEMENTS: usize = 150;

    /// Läuft gerade ein Spiel/Vollbild vorne? Gibt den Programmnamen zurück.
    pub fn gaming() -> Option<String> {
        unsafe {
            let mut state: QUERY_USER_NOTIFICATION_STATE = 0;
            // 3 = Direct3D-Vollbild (sicher ein Spiel). 2 = „beschäftigt“ meldet Windows auch bei Präsentationen und
            // Vollbild-Videos: zählt nur zusammen mit einem randlosen Fenster über den ganzen Bildschirm.
            let gemeldet = SHQueryUserNotificationState(&mut state) == 0;
            let d3d = gemeldet && state == 3;
            let fg = GetForegroundWindow();
            if fg.is_null() {
                return None;
            }
            let mut cls = [0u16; 64];
            let n = GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32);
            let class = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
            if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
                return None;
            }
            // Randloses Fenster, das den ganzen Bildschirm bedeckt (so laufen die meisten Spiele heute)
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(fg, &mut r);
            let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            let covers = GetMonitorInfoW(mon, &mut mi) != 0
                && r.left <= mi.rcMonitor.left
                && r.top <= mi.rcMonitor.top
                && r.right >= mi.rcMonitor.right
                && r.bottom >= mi.rcMonitor.bottom;
            // Ein normal maximiertes Fenster (mit Titelleiste) ragt auf Bildschirmen ohne Taskleiste ebenfalls über
            // den Rand: Das ist Chrome oder Paint, kein Spiel. Nur randlose Fenster zählen.
            let stil = GetWindowLongW(fg, GWL_STYLE) as u32;
            let randlos = stil & WS_CAPTION != WS_CAPTION && IsZoomed(fg) == 0;
            if !(d3d || (covers && randlos)) {
                return None;
            }
            let w = desktop::imp::windows(&desktop::monitors()).into_iter().find(|w| w.id == fg as isize);
            let app = w.map(|w| w.app).unwrap_or_else(|| "ein Programm".into());
            // Browser im Vollbild (Video) zählt auch: er schaut gerade
            if app.eq_ignore_ascii_case("nova") {
                return None;
            }
            Some(app)
        }
    }

    fn find_window(want: &str) -> Result<desktop::WindowInfo, String> {
        let want = want.to_lowercase();
        let list = desktop::imp::windows(&desktop::monitors());
        list.iter()
            .find(|w| w.title.to_lowercase().contains(&want) || w.app.to_lowercase() == want)
            .or_else(|| list.iter().find(|w| w.app.to_lowercase().contains(&want)))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "Kein Fenster „{want}“. Offen: {}",
                    list.iter().take(25).map(|w| format!("{} ({})", w.title, w.app)).collect::<Vec<_>>().join("; ")
                )
            })
    }

    fn label(e: &UIElement) -> String {
        let name = e.get_name().unwrap_or_default();
        let id = e.get_automation_id().unwrap_or_default();
        if name.trim().is_empty() { id } else { name }
    }

    /// Alle sichtbaren Elemente in fester Reihenfolge (Nummern bleiben gleich, solange sich das Fenster nicht ändert).
    fn walk(auto: &UIAutomation, root: &UIElement) -> Vec<UIElement> {
        walk_bis(auto, root, None)
    }

    /// Wie `walk`, hört aber zur Zeit `bis` auf (die Reihenfolge und damit die Nummern bleiben dieselben).
    fn walk_bis(auto: &UIAutomation, root: &UIElement, bis: Option<std::time::Instant>) -> Vec<UIElement> {
        let mut out = vec![];
        let Ok(walker) = auto.get_control_view_walker() else { return out };
        fn rec(w: &uiautomation::UITreeWalker, e: &UIElement, depth: usize, out: &mut Vec<UIElement>, bis: Option<std::time::Instant>) {
            if out.len() >= MAX_ELEMENTS || depth > 25 {
                return;
            }
            let mut child = w.get_first_child(e).ok();
            while let Some(c) = child {
                if out.len() >= MAX_ELEMENTS || bis.is_some_and(|b| std::time::Instant::now() > b) {
                    return;
                }
                if !c.is_offscreen().unwrap_or(false) {
                    let useful = !label(&c).trim().is_empty()
                        || matches!(c.get_control_type(), Ok(ControlType::Edit) | Ok(ControlType::Button));
                    if useful {
                        out.push(c.clone());
                    }
                    rec(w, &c, depth + 1, out, bis);
                }
                child = w.get_next_sibling(&c).ok();
            }
        }
        rec(&walker, root, 0, &mut out, bis);
        out
    }

    fn rechteck(e: &UIElement) -> Option<(i32, i32, i32, i32)> {
        let r = e.get_bounding_rectangle().ok()?;
        let (l, o, rr, u) = (r.get_left(), r.get_top(), r.get_right(), r.get_bottom());
        (rr - l >= 4 && u - o >= 4).then_some((l, o, rr, u))
    }

    pub fn elements_lage(hwnd: isize, grenze_ms: u64) -> Vec<super::Element> {
        let bis = std::time::Instant::now() + std::time::Duration::from_millis(grenze_ms);
        let Ok(auto) = UIAutomation::new() else { return vec![] };
        let Ok(root) = auto.element_from_handle(Handle::from(hwnd)) else { return vec![] };
        let mut out = vec![];
        for (i, e) in walk_bis(&auto, &root, Some(bis)).iter().enumerate() {
            // Die Lage abzufragen kostet auch Zeit: etwas Nachlauf erlauben, dann aufhören
            if std::time::Instant::now() > bis + std::time::Duration::from_millis(grenze_ms / 2) {
                break;
            }
            let name = label(e);
            let Some(rect) = rechteck(e) else { continue };
            if name.trim().is_empty() {
                continue;
            }
            let art = e.get_control_type().map(|t| format!("{t:?}")).unwrap_or_default();
            out.push(super::Element { nr: i + 1, art, name: name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect(), rect });
        }
        out
    }

    pub fn element_centre(window: &str, target: &str) -> Result<(i32, i32), String> {
        let w = find_window(window)?;
        let auto = UIAutomation::new().map_err(|e| e.to_string())?;
        let root = window_root(&auto, &w)?;
        let els = walk(&auto, &root);
        let e = pick(&els, target).ok_or_else(|| format!("Kein Element „{target}“ in diesem Fenster."))?;
        let (l, o, r, u) = rechteck(&e).ok_or("Das Element hat keine sichtbare Lage.")?;
        Ok(((l + r) / 2, (o + u) / 2))
    }

    pub fn element_at(x: i32, y: i32) -> String {
        let Ok(auto) = UIAutomation::new() else { return String::new() };
        auto.element_from_point(uiautomation::types::Point::new(x, y)).and_then(|e| e.get_name()).unwrap_or_default()
    }

    fn window_root(auto: &UIAutomation, w: &desktop::WindowInfo) -> Result<UIElement, String> {
        auto.element_from_handle(Handle::from(w.id)).map_err(|e| format!("Fenster nicht lesbar: {e}"))
    }

    pub fn elements(want: &str) -> Result<String, String> {
        if want.trim().is_empty() {
            let list = desktop::imp::windows(&desktop::monitors());
            return Ok(list.iter().map(|w| format!("{} ({})", w.title, w.app)).collect::<Vec<_>>().join("\n"));
        }
        let w = find_window(want)?;
        let auto = UIAutomation::new().map_err(|e| e.to_string())?;
        let root = window_root(&auto, &w)?;
        let els = walk(&auto, &root);
        let mut out = format!("Fenster: {} ({}){}\n", w.title, w.app, if w.minimized { ", minimiert" } else { "" });
        for (i, e) in els.iter().enumerate() {
            let kind = e.get_control_type().map(|t| format!("{t:?}")).unwrap_or_default();
            let mut s = format!("[{}] {kind} „{}“", i + 1, label(e).chars().take(100).collect::<String>());
            if let Ok(v) = e.get_pattern::<UIValuePattern>() {
                if let Ok(val) = v.get_value() {
                    if !val.is_empty() {
                        s.push_str(&format!(" = „{}“", val.chars().take(60).collect::<String>()));
                    }
                }
            }
            out.push_str(&s);
            out.push('\n');
        }
        if els.is_empty() {
            out.push_str("(Keine Elemente lesbar – das Programm unterstützt UI Automation nicht, z. B. ein Spiel.)");
        }
        Ok(out.trim_end().to_string())
    }

    fn pick(els: &[UIElement], target: &str) -> Option<UIElement> {
        if let Ok(n) = target.trim().trim_matches(|c| c == '[' || c == ']').parse::<usize>() {
            return els.get(n.checked_sub(1)?).cloned();
        }
        let t = target.to_lowercase();
        els.iter()
            .find(|e| label(e).to_lowercase() == t)
            .or_else(|| els.iter().find(|e| label(e).to_lowercase().contains(&t)))
            .cloned()
    }

    pub fn operate(window: &str, target: &str, action: &str, text: &str) -> Result<String, String> {
        let w = find_window(window)?;
        let auto = UIAutomation::new().map_err(|e| e.to_string())?;
        let root = window_root(&auto, &w)?;
        let els = walk(&auto, &root);
        let e = pick(&els, target).ok_or_else(|| format!("Element „{target}“ nicht gefunden. Lies fenster_elemente neu."))?;
        let name = label(&e);
        if action.starts_with("text") || action.starts_with("schreib") {
            let v = e.get_pattern::<UIValuePattern>().map_err(|_| format!("„{name}“ ist kein Textfeld."))?;
            v.set_value(text).map_err(|err| format!("Text setzen ging nicht: {err}"))?;
            return Ok(format!("Text in „{name}“ gesetzt."));
        }
        if action.starts_with("zu") {
            if let Ok(p) = e.get_pattern::<UIExpandCollapsePattern>() {
                if p.collapse().is_ok() {
                    return Ok(format!("„{name}“ zugeklappt."));
                }
            }
        }
        if action.starts_with("auf") {
            if let Ok(p) = e.get_pattern::<UIExpandCollapsePattern>() {
                if p.expand().is_ok() {
                    return Ok(format!("„{name}“ aufgeklappt."));
                }
            }
        }
        // Klicken: der passende Weg je nach Element, alles ohne Mauszeiger
        if let Ok(p) = e.get_pattern::<UIInvokePattern>() {
            if p.invoke().is_ok() {
                return Ok(format!("„{name}“ gedrückt."));
            }
        }
        if let Ok(p) = e.get_pattern::<UITogglePattern>() {
            if p.toggle().is_ok() {
                return Ok(format!("„{name}“ umgeschaltet."));
            }
        }
        if let Ok(p) = e.get_pattern::<UISelectionItemPattern>() {
            if p.select().is_ok() {
                return Ok(format!("„{name}“ ausgewählt."));
            }
        }
        if let Ok(p) = e.get_pattern::<UIExpandCollapsePattern>() {
            if p.expand().is_ok() {
                return Ok(format!("„{name}“ aufgeklappt."));
            }
        }
        if let Ok(p) = e.get_pattern::<UILegacyIAccessiblePattern>() {
            if p.do_default_action().is_ok() {
                return Ok(format!("„{name}“ ausgelöst."));
            }
        }
        Err(format!(
            "„{name}“ lässt sich im Hintergrund nicht bedienen. Alternativen: fenster_tippen, handy_steuern, oder ihn fragen (maus_erlauben)."
        ))
    }

    /// Alle beschrifteten Knöpfe eines Fensters. Fragt Windows gezielt nach Knöpfen (das geht auch bei Fenstern mit
    /// tausenden Elementen wie Spotify schnell) statt den ganzen Baum abzulaufen.
    fn knoepfe_in(auto: &UIAutomation, hwnd: isize) -> Vec<(String, UIElement)> {
        let Ok(root) = auto.element_from_handle(Handle::from(hwnd)) else { return vec![] };
        // 50000 = Button
        let Ok(bed) = auto.create_property_condition(uiautomation::types::UIProperty::ControlType, uiautomation::variants::Variant::from(50000i32), None) else {
            return vec![];
        };
        root.find_all(uiautomation::types::TreeScope::Descendants, &bed)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|e| {
                let n = label(&e).split_whitespace().collect::<Vec<_>>().join(" ");
                (!n.is_empty()).then_some((n, e))
            })
            .collect()
    }

    pub fn button_names(fenster: &[isize]) -> Vec<String> {
        let Ok(auto) = UIAutomation::new() else { return vec![] };
        fenster.iter().flat_map(|&h| knoepfe_in(&auto, h)).map(|(n, _)| n).collect()
    }

    pub fn press_chosen(fenster: &[isize], grenze_ms: u64, wahl: &dyn Fn(&[String]) -> Option<usize>) -> Result<String, String> {
        let auto = UIAutomation::new().map_err(|e| e.to_string())?;
        let bis = std::time::Instant::now() + std::time::Duration::from_millis(grenze_ms);
        loop {
            for &h in fenster {
                let k = knoepfe_in(&auto, h);
                let namen: Vec<String> = k.iter().map(|(n, _)| n.clone()).collect();
                let Some(i) = wahl(&namen).filter(|&i| i < k.len()) else { continue };
                let e = &k[i].1;
                let gedrueckt = e.get_pattern::<UIInvokePattern>().is_ok_and(|p| p.invoke().is_ok())
                    || e.get_pattern::<UILegacyIAccessiblePattern>().is_ok_and(|p| p.do_default_action().is_ok());
                return if gedrueckt { Ok(namen[i].clone()) } else { Err(format!("„{}“ ließ sich nicht drücken.", namen[i])) };
            }
            if std::time::Instant::now() >= bis {
                return Err("kein passender Knopf gefunden".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }

    pub fn post_keys(window: &str, text: &str, key: &str) -> Result<String, String> {
        let w = find_window(window)?;
        let hwnd = w.id as HWND;
        unsafe {
            for ch in text.encode_utf16() {
                PostMessageW(hwnd, WM_CHAR, ch as usize, 1);
            }
            if !key.is_empty() {
                let vk = match key.to_lowercase().as_str() {
                    "enter" | "return" => VK_RETURN,
                    "tab" => VK_TAB,
                    "escape" | "esc" => VK_ESCAPE,
                    "space" | "leertaste" => VK_SPACE,
                    "hoch" | "up" => VK_UP,
                    "runter" | "down" => VK_DOWN,
                    "links" | "left" => VK_LEFT,
                    "rechts" | "right" => VK_RIGHT,
                    other => return Err(format!("Taste „{other}“ kenne ich nicht.")),
                };
                PostMessageW(hwnd, WM_KEYDOWN, vk as usize, 1);
                PostMessageW(hwnd, WM_KEYUP, vk as usize, 0xC000_0001);
            }
        }
        Ok(format!("An „{}“ geschickt (im Hintergrund). Ob es ankam, siehst du mit fenster_elemente.", w.title))
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn gaming() -> Option<String> {
        None
    }
    pub fn elements(_: &str) -> Result<String, String> {
        Err("Geht nur unter Windows.".into())
    }
    pub fn operate(_: &str, _: &str, _: &str, _: &str) -> Result<String, String> {
        Err("Geht nur unter Windows.".into())
    }
    pub fn elements_lage(_: isize, _: u64) -> Vec<super::Element> {
        vec![]
    }
    pub fn button_names(_: &[isize]) -> Vec<String> {
        vec![]
    }
    pub fn press_chosen(_: &[isize], _: u64, _: &dyn Fn(&[String]) -> Option<usize>) -> Result<String, String> {
        Err("Nur unter Windows.".into())
    }
    pub fn element_centre(_: &str, _: &str) -> Result<(i32, i32), String> {
        Err("Nur unter Windows.".into())
    }
    pub fn element_at(_: i32, _: i32) -> String {
        String::new()
    }
    pub fn post_keys(_: &str, _: &str, _: &str) -> Result<String, String> {
        Err("Geht nur unter Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_permission_expires() {
        let p = HintergrundPlugin;
        assert!(!mouse_blocked(), "ohne Spiel nie gesperrt");
        let r = p.handle("maus_erlauben", &json!({"minuten": 2})).unwrap();
        assert!(r.contains("2 Minuten"));
        assert!(MOUSE_OK_UNTIL.load(Ordering::SeqCst) > now());
        assert!(p.context().is_empty());
    }
}
