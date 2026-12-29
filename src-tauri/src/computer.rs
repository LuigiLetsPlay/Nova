//! Computer Use unter Windows: Screenshot (xcap), Maus und Tastatur (enigo).
//!
//! Während Nova steuert, wird sein Fenster minimiert und oben eine kleine Leiste „Nova steuert deinen PC – Esc
//! stoppt“ eingeblendet. Die Leiste ist für Screenshots unsichtbar. Esc (echte Taste) stoppt sofort.

use nova_core::computer::{ComputerDriver, ComputerOutput};
use serde_json::Value;
use crate::desktop;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

pub struct Control {
    pub app: AppHandle,
    /// Setzen = Nova hört auf (gleiche Flagge wie im Gehirn)
    pub stop: Arc<AtomicBool>,
    /// Nova steuert gerade
    pub active: Arc<AtomicBool>,
    /// Nova drückt selbst gerade Esc -> nicht als Stopp werten
    pub own_escape: Arc<AtomicBool>,
    /// Bildschirm, auf dem Nova arbeitet (1 = links, 0 = Hauptbildschirm)
    pub monitor: Arc<AtomicUsize>,
    /// Fenster, das vorher vorne war (z.B. das Spiel) – bekommt am Ende den Fokus zurück
    pub previous: AtomicIsize,
    /// Novas Fenster wurde aus dem Weg geräumt
    pub hid_nova: AtomicBool,
    /// Die schnelle Hand aus dem Live-Gespräch: Er hat es gerade selbst befohlen, also gilt die Spiel-Sperre nicht
    /// (Stopp per Esc und „er greift selbst zur Maus“ gelten weiter).
    pub spiel_egal: bool,
    /// Wie der Mauszeiger fährt: 0 = springt (Gehirn-Steuerung), 1 gemütlich, 2 normal, 3 schnell (flüssig gleiten)
    pub tempo: std::sync::atomic::AtomicU8,
}

impl Control {
    pub(crate) fn nova_window(&self) -> isize {
        #[cfg(windows)]
        if let Some(h) = self.app.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
            return h.0 as isize;
        }
        0
    }

    fn show_bar(&self, show: bool) {
        if let Some(bar) = self.app.get_webview_window("control") {
            if show {
                // Leiste oben auf dem Bildschirm, auf dem Nova arbeitet
                let mons = desktop::monitors();
                if !mons.is_empty() {
                    let m = &mons[desktop::selected_index(&mons, self.monitor.load(Ordering::SeqCst))];
                    let width = 420.0 * bar.scale_factor().unwrap_or(1.0);
                    let x = m.x as f64 + (m.width as f64 - width) / 2.0;
                    let _ = bar.set_position(tauri::PhysicalPosition::new(x as i32, m.y + 12));
                }
                let _ = bar.show();
            } else {
                let _ = bar.hide();
            }
        }
    }
}

impl Control {
    /// Für die schnelle Steuerung aus dem Live-Gespräch: Stopp-Leiste und Esc-Wache wie sonst, aber Novas Fenster
    /// bleibt, wo es ist (darin läuft das Gespräch), und es gibt keine Wartezeit.
    pub fn leicht_beginnen(&self) {
        self.active.store(true, Ordering::SeqCst);
        let _ = self.app.emit("nova-control", true);
        self.show_bar(true);
        imp::watch_escape(self.active.clone(), self.stop.clone(), self.own_escape.clone(), self.app.clone());
    }

    pub fn leicht_beenden(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.show_bar(false);
        let _ = self.app.emit("nova-control", false);
    }
}

impl ComputerDriver for Control {
    fn begin(&self) {
        self.active.store(true, Ordering::SeqCst);
        let _ = self.app.emit("nova-control", true);
        let nova = self.nova_window();
        self.previous.store(desktop::imp::foreground(), Ordering::SeqCst);
        // Novas Fenster nur aus dem Weg räumen, wenn es auf dem Bildschirm liegt, auf dem er arbeitet
        let mons = desktop::monitors();
        let target = desktop::selected_index(&mons, self.monitor.load(Ordering::SeqCst)) + 1;
        let on_target = mons.is_empty() || desktop::imp::window_monitor(nova, &mons) == target;
        self.hid_nova.store(on_target, Ordering::SeqCst);
        if on_target {
            if let Some(main) = self.app.get_webview_window("main") {
                let _ = main.minimize();
            }
        }
        self.show_bar(true);
        imp::watch_escape(self.active.clone(), self.stop.clone(), self.own_escape.clone(), self.app.clone());
        // Minimier-Animation abwarten, sonst ist Novas Fenster noch auf dem ersten Screenshot
        std::thread::sleep(std::time::Duration::from_millis(450));
    }

    fn end(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.show_bar(false);
        let nova = self.nova_window();
        if self.hid_nova.swap(false, Ordering::SeqCst) {
            desktop::imp::show_no_activate(nova);
        }
        // Wer vorher vorne war (z.B. dein Spiel), bekommt den Fokus zurück
        let previous = self.previous.swap(0, Ordering::SeqCst);
        if previous != 0 && previous != nova {
            let _ = desktop::imp::activate(previous);
        } else if let Some(main) = self.app.get_webview_window("main") {
            let _ = main.unminimize();
            let _ = main.show();
            let _ = main.set_focus();
        }
        let _ = self.app.emit("nova-control", false);
    }

    fn execute(&self, action: &str, input: &Value) -> Result<ComputerOutput, String> {
        // Zockt er gerade, gehören Maus und Tastatur ihm (nur Hinschauen ist erlaubt)
        if !self.spiel_egal && !matches!(action, "screenshot" | "zoom" | "wait" | "groesse" | "cursor_position") && crate::hintergrund::mouse_blocked() {
            return Err(crate::hintergrund::BLOCKED.into());
        }
        let eingabe = !matches!(action, "screenshot" | "zoom" | "wait" | "groesse" | "cursor_position");
        if eingabe {
            crate::leerlauf::eigene_eingabe(true);
        }
        let r = imp::execute(self, action, input);
        if eingabe {
            crate::leerlauf::eigene_eingabe(false);
        }
        r
    }
}

#[cfg(windows)]
mod imp {
    use super::Control;
    use base64::Engine;
    use enigo::{Axis, Button, Coordinate, Direction, Enigo, Keyboard, Mouse};
    use nova_core::computer::{coordinate, fit, parse_combo, ComputerOutput, Key, ScreenMap, SHOT_MAX_H, SHOT_MAX_W};
    use serde_json::Value;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tauri::{AppHandle, Emitter};
    use xcap::image::{self, imageops::FilterType, DynamicImage, RgbaImage};
    use xcap::Monitor;

    pub fn watch_escape(active: Arc<AtomicBool>, stop: Arc<AtomicBool>, own: Arc<AtomicBool>, app: AppHandle) {
        std::thread::spawn(move || {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
            // alten Tastenzustand verwerfen
            unsafe { GetAsyncKeyState(VK_ESCAPE as i32) };
            while active.load(Ordering::SeqCst) {
                let down = unsafe { GetAsyncKeyState(VK_ESCAPE as i32) } as u16 & 0x8000 != 0;
                if down && !own.load(Ordering::SeqCst) {
                    stop.store(true, Ordering::SeqCst);
                    let _ = app.emit("nova-stopped", ());
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });
    }

    /// Ein Foto eines Bildschirms als JPEG (base64), höchstens 1600 Pixel breit. `nr`: 1 = ganz links, 2 = der
    /// nächste … ; 0 = der Hauptbildschirm. Nur ansehen, nichts wird bedient.
    pub fn bildschirm_jpeg(nr: i64) -> Result<String, String> {
        let mut all = Monitor::all().map_err(|e| format!("Bildschirm nicht gefunden: {e}"))?;
        all.sort_by_key(|m| (m.x().unwrap_or(0), m.y().unwrap_or(0)));
        if all.is_empty() {
            return Err("Kein Bildschirm gefunden".into());
        }
        let idx = if nr >= 1 {
            (nr as usize - 1).min(all.len() - 1)
        } else {
            all.iter().position(|m| m.is_primary().unwrap_or(false)).unwrap_or(0)
        };
        let img = all[idx].capture_image().map_err(|e| format!("Screenshot fehlgeschlagen: {e}"))?;
        let (w, h) = (img.width(), img.height());
        let k = (1600.0 / w as f64).min(1.0);
        let klein = if k < 1.0 {
            DynamicImage::ImageRgba8(image::imageops::resize(&img, (w as f64 * k) as u32, (h as f64 * k) as u32, FilterType::Triangle))
        } else {
            DynamicImage::ImageRgba8(img)
        };
        let mut buf = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 80).encode_image(&klein.to_rgb8()).map_err(|e| e.to_string())?;
        Ok(base64::engine::general_purpose::STANDARD.encode(buf))
    }

    /// Der Bildschirm, auf dem Nova gerade arbeitet (gleiche Reihenfolge wie im Überblick: von links nach rechts).
    fn selected(c: &Control) -> Result<Monitor, String> {
        let mut all = Monitor::all().map_err(|e| format!("Bildschirm nicht gefunden: {e}"))?;
        all.sort_by_key(|m| (m.x().unwrap_or(0), m.y().unwrap_or(0)));
        let infos = crate::desktop::monitors();
        let idx = crate::desktop::selected_index(&infos, c.monitor.load(Ordering::SeqCst));
        if all.is_empty() {
            return Err("Kein Bildschirm gefunden".into());
        }
        let idx = idx.min(all.len() - 1);
        Ok(all.swap_remove(idx))
    }

    fn screen_map(m: &Monitor) -> Result<ScreenMap, String> {
        let e = |e: xcap::XCapError| e.to_string();
        Ok(ScreenMap::new(m.x().map_err(e)?, m.y().map_err(e)?, m.width().map_err(e)?, m.height().map_err(e)?))
    }

    fn capture(c: &Control) -> Result<(RgbaImage, ScreenMap), String> {
        let m = selected(c)?;
        let img = m.capture_image().map_err(|e| format!("Screenshot fehlgeschlagen: {e}"))?;
        let mut map = screen_map(&m)?;
        // Falls das Bild eine andere Größe hat als gemeldet (Skalierung), zählt das Bild.
        if img.width() != map.real_w || img.height() != map.real_h {
            map = ScreenMap::new(map.real_x, map.real_y, img.width(), img.height());
        }
        Ok((img, map))
    }

    fn encode(img: RgbaImage, w: u32, h: u32) -> Result<ComputerOutput, String> {
        let small = if (w, h) == (img.width(), img.height()) {
            DynamicImage::ImageRgba8(img)
        } else {
            DynamicImage::ImageRgba8(image::imageops::resize(&img, w, h, FilterType::Triangle))
        };
        let mut buf = Vec::new();
        let rgb = small.to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 80)
            .encode_image(&rgb)
            .map_err(|e| e.to_string())?;
        Ok(ComputerOutput::Image {
            media_type: "image/jpeg".into(),
            data_b64: base64::engine::general_purpose::STANDARD.encode(buf),
        })
    }

    fn to_enigo(k: Key) -> enigo::Key {
        use enigo::Key as E;
        match k {
            Key::Ctrl => E::Control,
            Key::Alt => E::Alt,
            Key::Shift => E::Shift,
            Key::Super => E::Meta,
            Key::Enter => E::Return,
            Key::Tab => E::Tab,
            Key::Escape => E::Escape,
            Key::Backspace => E::Backspace,
            Key::Delete => E::Delete,
            Key::Insert => E::Insert,
            Key::Space => E::Space,
            Key::Up => E::UpArrow,
            Key::Down => E::DownArrow,
            Key::Left => E::LeftArrow,
            Key::Right => E::RightArrow,
            Key::Home => E::Home,
            Key::End => E::End,
            Key::PageUp => E::PageUp,
            Key::PageDown => E::PageDown,
            Key::CapsLock => E::CapsLock,
            Key::PrintScreen => E::PrintScr,
            Key::F(n) => [
                E::F1, E::F2, E::F3, E::F4, E::F5, E::F6, E::F7, E::F8, E::F9, E::F10, E::F11, E::F12, E::F13, E::F14,
                E::F15, E::F16, E::F17, E::F18, E::F19, E::F20, E::F21, E::F22, E::F23, E::F24,
            ][(n.clamp(1, 24) - 1) as usize],
            Key::Char(c) => E::Unicode(c),
        }
    }

    fn err(e: impl std::fmt::Display) -> String {
        e.to_string()
    }

    /// Modifikatoren aus `text` ("shift", "ctrl+alt") halten, während `f` läuft.
    fn with_modifiers(enigo: &mut Enigo, input: &Value, f: impl FnOnce(&mut Enigo) -> Result<(), String>) -> Result<(), String> {
        let mods = match input.get("text").and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
            Some(t) => parse_combo(t)?,
            None => vec![],
        };
        for k in &mods {
            enigo.key(to_enigo(*k), Direction::Press).map_err(err)?;
        }
        let result = f(enigo);
        for k in mods.iter().rev() {
            let _ = enigo.key(to_enigo(*k), Direction::Release);
        }
        result
    }

    fn pause(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn secs(input: &Value, max: f64) -> Duration {
        Duration::from_secs_f64(input.get("duration").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.0, max))
    }

    pub fn execute(c: &Control, action: &str, input: &Value) -> Result<ComputerOutput, String> {
        let ok = || Ok(ComputerOutput::Text("OK".into()));
        match action {
            "screenshot" => {
                let (img, map) = capture(c)?;
                return encode(img, map.shot_w, map.shot_h);
            }
            "zoom" => {
                let (img, map) = capture(c)?;
                let region: Vec<f64> = input
                    .get("region")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default();
                let (x, y, w, h) = map.region_to_real(&region).ok_or("Ungültiger Bereich [x0, y0, x1, y1]")?;
                let crop = image::imageops::crop_imm(&img, x, y, w, h).to_image();
                let (tw, th) = fit(w, h, SHOT_MAX_W, SHOT_MAX_H);
                // Für Lesbarkeit auch vergrößern, bis die Standardgröße erreicht ist
                let s = (SHOT_MAX_W as f64 / w as f64).min(SHOT_MAX_H as f64 / h as f64);
                let (tw, th) = if s > 1.0 { ((w as f64 * s) as u32, (h as f64 * s) as u32) } else { (tw, th) };
                return encode(crop, tw.max(1), th.max(1));
            }
            // Wie groß ist das Bild, auf das sich Klick-Koordinaten beziehen? (ohne Foto)
            "groesse" => {
                let map = screen_map(&selected(c)?)?;
                return Ok(ComputerOutput::Text(format!("{}x{}", map.shot_w, map.shot_h)));
            }
            "wait" => {
                let until = std::time::Instant::now() + secs(input, 30.0);
                while std::time::Instant::now() < until && !c.stop.load(Ordering::SeqCst) {
                    pause(100);
                }
                return ok();
            }
            _ => {}
        }

        let map = screen_map(&selected(c)?)?;
        let mut enigo = Enigo::new(&enigo::Settings::default()).map_err(err)?;
        let tempo = c.tempo.load(Ordering::SeqCst);
        // Zeiger zu einem Punkt führen: flüssig gleiten (schnelle Hand) oder springen (Gehirn-Steuerung)
        let glide = |enigo: &mut Enigo, tx: i32, ty: i32, tempo: u8| -> Result<(), String> {
            let von = if tempo == 0 { (tx, ty) } else { enigo.location().unwrap_or((tx, ty)) };
            let (weg, takt) = nova_core::hand::gleitweg(von, (tx, ty), tempo);
            for (px, py) in weg {
                if c.stop.load(Ordering::SeqCst) {
                    return Err("Vom Nutzer gestoppt.".into());
                }
                enigo.move_mouse(px, py, Coordinate::Abs).map_err(err)?;
                if takt > 0 {
                    pause(takt);
                }
            }
            Ok(())
        };
        let move_to = |enigo: &mut Enigo, key: &str| -> Result<(), String> {
            if let Some((x, y)) = coordinate(input, key) {
                let (rx, ry) = map.to_real(x, y);
                glide(enigo, rx, ry, tempo)?;
                pause(if tempo == 0 { 40 } else { 25 });
            }
            Ok(())
        };
        match action {
            "left_click" | "right_click" | "middle_click" | "double_click" | "triple_click" => {
                move_to(&mut enigo, "coordinate")?;
                let (button, times) = match action {
                    "right_click" => (Button::Right, 1),
                    "middle_click" => (Button::Middle, 1),
                    "double_click" => (Button::Left, 2),
                    "triple_click" => (Button::Left, 3),
                    _ => (Button::Left, 1),
                };
                with_modifiers(&mut enigo, input, |e| {
                    for _ in 0..times {
                        e.button(button, Direction::Click).map_err(err)?;
                        pause(30);
                    }
                    Ok(())
                })?;
            }
            "left_click_drag" => {
                move_to(&mut enigo, "start_coordinate")?;
                let (x, y) = coordinate(input, "coordinate").ok_or("coordinate fehlt")?;
                let (tx, ty) = map.to_real(x, y);
                if tempo > 0 {
                    // Schnelle Hand: drücken, flüssig hinüberziehen (nicht zu hastig, sonst merkt das Programm das
                    // Ziehen nicht), loslassen
                    with_modifiers(&mut enigo, input, |e| {
                        e.button(Button::Left, Direction::Press).map_err(err)?;
                        pause(60);
                        let r = glide(e, tx, ty, tempo.min(2));
                        pause(60);
                        let _ = e.button(Button::Left, Direction::Release);
                        r
                    })?;
                } else {
                    with_modifiers(&mut enigo, input, |e| {
                        let (sx, sy) = e.location().map_err(err)?;
                        e.button(Button::Left, Direction::Press).map_err(err)?;
                        for i in 1..=12 {
                            let f = i as f64 / 12.0;
                            let px = sx + ((tx - sx) as f64 * f) as i32;
                            let py = sy + ((ty - sy) as f64 * f) as i32;
                            e.move_mouse(px, py, Coordinate::Abs).map_err(err)?;
                            pause(15);
                        }
                        e.button(Button::Left, Direction::Release).map_err(err)
                    })?;
                }
            }
            // Freihand zeichnen: mehrere Striche, jeder mit gedrückter linker Taste durch alle seine Punkte
            "draw" => {
                let striche = input.get("strokes").and_then(Value::as_array).ok_or("strokes fehlt")?;
                let takt = match tempo {
                    1 => 10,
                    2 => 5,
                    _ => 3,
                };
                for strich in striche {
                    let punkte: Vec<(i32, i32)> = strich
                        .as_array()
                        .map(|l| l.iter().filter_map(|p| Some(map.to_real(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect())
                        .unwrap_or_default();
                    if punkte.len() < 2 {
                        continue;
                    }
                    glide(&mut enigo, punkte[0].0, punkte[0].1, tempo.max(1))?;
                    pause(30);
                    enigo.button(Button::Left, Direction::Press).map_err(err)?;
                    pause(30);
                    let r = (|| -> Result<(), String> {
                        for w in punkte.windows(2) {
                            let ((ax, ay), (bx, by)) = (w[0], w[1]);
                            let weit = (((bx - ax) as f64).powi(2) + ((by - ay) as f64).powi(2)).sqrt();
                            let n = (weit / 8.0).ceil().max(1.0) as i32;
                            for i in 1..=n {
                                if c.stop.load(Ordering::SeqCst) {
                                    return Err("Vom Nutzer gestoppt.".into());
                                }
                                let f = i as f64 / n as f64;
                                enigo.move_mouse(ax + ((bx - ax) as f64 * f).round() as i32, ay + ((by - ay) as f64 * f).round() as i32, Coordinate::Abs).map_err(err)?;
                                pause(takt);
                            }
                            pause(12); // an der Ecke kurz halten, sonst rundet das Malprogramm sie ab
                        }
                        Ok(())
                    })();
                    let _ = enigo.button(Button::Left, Direction::Release);
                    r?;
                    pause(40);
                }
            }
            "mouse_move" => move_to(&mut enigo, "coordinate")?,
            "left_mouse_down" => enigo.button(Button::Left, Direction::Press).map_err(err)?,
            "left_mouse_up" => enigo.button(Button::Left, Direction::Release).map_err(err)?,
            "cursor_position" => {
                let (x, y) = enigo.location().map_err(err)?;
                let (sx, sy) = map.to_shot(x, y);
                return Ok(ComputerOutput::Text(format!("X={sx}, Y={sy}")));
            }
            "scroll" => {
                move_to(&mut enigo, "coordinate")?;
                let amount = input.get("scroll_amount").and_then(Value::as_i64).unwrap_or(3).clamp(1, 50) as i32;
                let (axis, sign) = match input.get("scroll_direction").and_then(Value::as_str).unwrap_or("down") {
                    "up" => (Axis::Vertical, -1),
                    "left" => (Axis::Horizontal, -1),
                    "right" => (Axis::Horizontal, 1),
                    _ => (Axis::Vertical, 1),
                };
                with_modifiers(&mut enigo, input, |e| e.scroll(amount * sign, axis).map_err(err))?;
            }
            "type" => {
                let text = input.get("text").and_then(Value::as_str).unwrap_or("");
                for (i, line) in text.split('\n').enumerate() {
                    if c.stop.load(Ordering::SeqCst) {
                        return Err("Vom Nutzer gestoppt.".into());
                    }
                    if i > 0 {
                        enigo.key(enigo::Key::Return, Direction::Click).map_err(err)?;
                    }
                    if !line.is_empty() {
                        enigo.text(line).map_err(err)?;
                    }
                }
            }
            "key" | "hold_key" => {
                let keys = parse_combo(input.get("text").and_then(Value::as_str).unwrap_or(""))?;
                let has_esc = keys.contains(&Key::Escape);
                c.own_escape.store(has_esc, Ordering::SeqCst);
                let repeat = if action == "key" {
                    input.get("repeat").and_then(Value::as_u64).unwrap_or(1).clamp(1, 100)
                } else {
                    1
                };
                let result = (|| -> Result<(), String> {
                    for _ in 0..repeat {
                        for k in &keys {
                            enigo.key(to_enigo(*k), Direction::Press).map_err(err)?;
                        }
                        if action == "hold_key" {
                            std::thread::sleep(secs(input, 30.0));
                        } else {
                            pause(25);
                        }
                        for k in keys.iter().rev() {
                            enigo.key(to_enigo(*k), Direction::Release).map_err(err)?;
                        }
                        pause(25);
                    }
                    Ok(())
                })();
                if has_esc {
                    pause(120);
                    c.own_escape.store(false, Ordering::SeqCst);
                }
                result?;
            }
            other => return Err(format!("Unbekannte Aktion: {other}")),
        }
        pause(if tempo == 0 { 120 } else { 30 }); // der Oberfläche kurz Zeit zum Reagieren geben (die schnelle Hand wartet selbst)
        ok()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Control;
    use nova_core::computer::ComputerOutput;
    use serde_json::Value;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use tauri::AppHandle;

    pub fn watch_escape(_: Arc<AtomicBool>, _: Arc<AtomicBool>, _: Arc<AtomicBool>, _: AppHandle) {}

    pub fn execute(_: &Control, _: &str, _: &Value) -> Result<ComputerOutput, String> {
        Err("Bildschirmsteuerung gibt es bisher nur unter Windows.".into())
    }

    pub fn bildschirm_jpeg(_: i64) -> Result<String, String> {
        Err("Bildschirm ansehen gibt es bisher nur unter Windows.".into())
    }
}

/// Foto eines Bildschirms als JPEG (base64). Nur ansehen.
pub fn bildschirm_jpeg(nr: i64) -> Result<String, String> {
    imp::bildschirm_jpeg(nr)
}
