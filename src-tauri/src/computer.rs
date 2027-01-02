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
    /// Nur dieser Teil des Schreibtischs (x, y, Breite, Höhe in echten Punkten) ist im Bild – z. B. das vordere Fenster,
    /// herangeholt. Klick-Koordinaten beziehen sich dann darauf. None = der ganze gewählte Bildschirm.
    pub ausschnitt: std::sync::Mutex<Option<(i32, i32, u32, u32)>>,
}

impl Control {
    pub fn ausschnitt_setzen(&self, a: Option<(i32, i32, u32, u32)>) {
        *self.ausschnitt.lock().unwrap_or_else(|e| e.into_inner()) = a;
    }

    pub fn ausschnitt_jetzt(&self) -> Option<(i32, i32, u32, u32)> {
        *self.ausschnitt.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Wo steht der Mauszeiger gerade (echte Bildschirm-Punkte)?
pub fn zeiger_roh() -> Option<(i32, i32)> {
    imp::zeiger_roh()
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
    use enigo::{Axis, Button, Direction, Enigo, Keyboard, Mouse};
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

    /// Fotos mehrerer Bildschirme (Nummern wie oben, 1 = ganz links), kleiner (höchstens 1280 breit), damit mehrere
    /// in eine Anfrage passen.
    pub fn bildschirme_jpeg(nummern: &[usize]) -> Result<Vec<String>, String> {
        let mut all = Monitor::all().map_err(|e| format!("Bildschirm nicht gefunden: {e}"))?;
        all.sort_by_key(|m| (m.x().unwrap_or(0), m.y().unwrap_or(0)));
        let mut out = Vec::new();
        for nr in nummern {
            let Some(m) = all.get(nr.saturating_sub(1)) else { continue };
            let img = m.capture_image().map_err(|e| format!("Screenshot fehlgeschlagen: {e}"))?;
            let (w, h) = (img.width(), img.height());
            // Hochformat: nach der Höhe begrenzen, sonst nach der Breite
            let k = if h > w { (1400.0 / h as f64).min(1.0) } else { (1280.0 / w as f64).min(1.0) };
            let klein = if k < 1.0 {
                DynamicImage::ImageRgba8(image::imageops::resize(&img, (w as f64 * k) as u32, (h as f64 * k) as u32, FilterType::Triangle))
            } else {
                DynamicImage::ImageRgba8(img)
            };
            let mut buf = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 78).encode_image(&klein.to_rgb8()).map_err(|e| e.to_string())?;
            out.push(base64::engine::general_purpose::STANDARD.encode(buf));
        }
        Ok(out)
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

    /// Die Umrechnung Bild ↔ Bildschirm, die gerade gilt: der gewählte Ausschnitt (vorderes Fenster) oder der ganze
    /// gewählte Bildschirm.
    fn karte(c: &Control) -> Result<ScreenMap, String> {
        match c.ausschnitt_jetzt() {
            Some((x, y, b, h)) => Ok(ScreenMap::ausschnitt(x, y, b, h)),
            None => screen_map(&selected(c)?),
        }
    }

    fn capture(c: &Control) -> Result<(RgbaImage, ScreenMap), String> {
        let m = selected(c)?;
        let img = m.capture_image().map_err(|e| format!("Screenshot fehlgeschlagen: {e}"))?;
        let mut map = screen_map(&m)?;
        if let Some((ax, ay, ab, ah)) = c.ausschnitt_jetzt() {
            // Nur den Ausschnitt herausschneiden (das Foto kann anders skaliert sein als die gemeldete Größe)
            let (fx, fy) = (img.width() as f64 / map.real_w.max(1) as f64, img.height() as f64 / map.real_h.max(1) as f64);
            let x = (((ax - map.real_x).max(0)) as f64 * fx).round() as u32;
            let y = (((ay - map.real_y).max(0)) as f64 * fy).round() as u32;
            let b = ((ab as f64 * fx).round() as u32).min(img.width().saturating_sub(x));
            let h = ((ah as f64 * fy).round() as u32).min(img.height().saturating_sub(y));
            if b >= 100 && h >= 80 {
                let teil = image::imageops::crop_imm(&img, x, y, b, h).to_image();
                return Ok((teil, ScreenMap::ausschnitt(ax, ay, ab, ah)));
            }
        }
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

    pub fn zeiger_roh() -> Option<(i32, i32)> {
        zeiger_jetzt()
    }

    fn zeiger_jetzt() -> Option<(i32, i32)> {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut p = POINT { x: 0, y: 0 };
        (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
    }

    /// Bewegt den Mauszeiger auf einen Punkt des gesamten Schreibtischs (alle Bildschirme, auch links vom
    /// Hauptbildschirm). Als echte Maus-Eingabe, damit Programme Ziehen und Zeichnen mitbekommen.
    /// (enigo rechnet absolute Punkte nur für den Hauptbildschirm um: Auf den anderen kam der Zeiger nie an.)
    fn maus_setzen(x: i32, y: i32) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        };
        unsafe {
            let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (vb, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            let eingabe = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: nova_core::hand::maus_norm(x, vx, vb),
                        dy: nova_core::hand::maus_norm(y, vy, vh),
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            SendInput(1, &eingabe, std::mem::size_of::<INPUT>() as i32);
        }
    }

    /// Wie `maus_setzen`, prüft aber, ob der Zeiger wirklich dort steht, und hilft sonst nach. Fehler, wenn Windows
    /// ihn nicht dorthin lässt – dann wäre jeder Klick danach an der falschen Stelle.
    fn maus_genau(x: i32, y: i32) -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;
        let da = || {
            for _ in 0..4 {
                if zeiger_jetzt().is_some_and(|(ix, iy)| (ix - x).abs() <= 3 && (iy - y).abs() <= 3) {
                    return true;
                }
                pause(4);
            }
            false
        };
        maus_setzen(x, y);
        if da() {
            return Ok(());
        }
        unsafe { SetCursorPos(x, y) };
        maus_setzen(x, y);
        if da() {
            return Ok(());
        }
        let ist = zeiger_jetzt().map(|(a, b)| format!("{a}, {b}")).unwrap_or_else(|| "unbekannt".into());
        Err(format!("Der Mauszeiger kommt nicht an der Stelle an (soll {x}, {y}; ist {ist}). Bewegt er gerade selbst die Maus, oder sperrt ein Programm den Zeiger?"))
    }

    /// Zählt im Bereich `(x0, y0, x1, y1)` die Bildpunkte, die sich zwischen zwei Fotos deutlich unterscheiden.
    fn unterschied(a: &RgbaImage, b: &RgbaImage, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> u64 {
        if a.dimensions() != b.dimensions() {
            return u64::MAX;
        }
        let (x1, y1) = (x1.min(a.width()), y1.min(a.height()));
        let mut n = 0u64;
        for y in y0..y1 {
            for x in x0..x1 {
                let (p, q) = (a.get_pixel(x, y).0, b.get_pixel(x, y).0);
                let d = (p[0] as i32 - q[0] as i32).abs() + (p[1] as i32 - q[1] as i32).abs() + (p[2] as i32 - q[2] as i32).abs();
                if d > 60 {
                    n += 1;
                }
            }
        }
        n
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
                let map = karte(c)?;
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

        let map = karte(c)?;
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
                maus_setzen(px, py);
                if takt > 0 {
                    pause(takt);
                }
            }
            // Am Ziel nachsehen, ob der Zeiger wirklich dort steht (sonst ginge der Klick daneben)
            maus_genau(tx, ty)
        };
        let move_to = |enigo: &mut Enigo, key: &str| -> Result<(), String> {
            // „real“: schon ein echter Bildschirm-Punkt (z. B. die Mitte eines Bedienelements)
            if let Some((x, y)) = coordinate(input, "real").filter(|_| key == "coordinate") {
                glide(enigo, x.round() as i32, y.round() as i32, tempo)?;
                pause(if tempo == 0 { 40 } else { 25 });
            } else if let Some((x, y)) = coordinate(input, key) {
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
                            maus_setzen(px, py);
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
                let alle: Vec<Vec<(i32, i32)>> = striche
                    .iter()
                    .map(|strich| {
                        strich
                            .as_array()
                            .map(|l| l.iter().filter_map(|p| Some(map.to_real(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect())
                            .unwrap_or_default()
                    })
                    .filter(|p: &Vec<(i32, i32)>| p.len() >= 2)
                    .collect();
                if alle.is_empty() {
                    return Err("Keine Striche zum Zeichnen.".into());
                }
                // Foto vorher: Damit lässt sich danach ehrlich sagen, ob wirklich etwas aufs Blatt gekommen ist
                let vorher = capture(c).ok();
                let mut laenge = 0.0;
                for punkte in &alle {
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
                                maus_setzen(ax + ((bx - ax) as f64 * f).round() as i32, ay + ((by - ay) as f64 * f).round() as i32);
                                pause(takt);
                            }
                            laenge += weit;
                            pause(12); // an der Ecke kurz halten, sonst rundet das Malprogramm sie ab
                        }
                        Ok(())
                    })();
                    let _ = enigo.button(Button::Left, Direction::Release);
                    r?;
                    pause(40);
                }
                // Zeiger aus dem Bild nehmen ist nicht nötig (Fotos enthalten ihn nicht). Kurz warten, dann vergleichen.
                pause(220);
                if let (Some((davor, karte)), Ok((danach, _))) = (vorher, capture(c)) {
                    let xs = alle.iter().flatten().map(|p| p.0 - karte.real_x);
                    let ys = alle.iter().flatten().map(|p| p.1 - karte.real_y);
                    let (x0, x1) = (xs.clone().min().unwrap_or(0) - 8, xs.max().unwrap_or(0) + 8);
                    let (y0, y1) = (ys.clone().min().unwrap_or(0) - 8, ys.max().unwrap_or(0) + 8);
                    let bereich = (x0.max(0) as u32, y0.max(0) as u32, x1.max(0) as u32, y1.max(0) as u32);
                    let n = unterschied(&davor, &danach, bereich);
                    if !nova_core::hand::gezeichnet_sichtbar(n, laenge) {
                        return Ok(ComputerOutput::Text("NICHTS_ZU_SEHEN".into()));
                    }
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

    pub fn bildschirme_jpeg(_: &[usize]) -> Result<Vec<String>, String> {
        Err("Bildschirm ansehen gibt es bisher nur unter Windows.".into())
    }

    pub fn zeiger_roh() -> Option<(i32, i32)> {
        None
    }
}

/// Fotos seiner Bildschirme für „bildschirm_ansehen“: `wunsch` leer oder „alle“ = alle (höchstens 4), sonst Nummer
/// oder Wort („zweit“, „haupt“, „hochformat“ …). Jedes Foto mit Beschreibung, welcher Bildschirm das ist.
pub fn bildschirme_fuer_ki(wunsch: &str) -> Result<Vec<(String, String)>, String> {
    let schirme = crate::desktop::schirme();
    if schirme.is_empty() {
        return Err("Kein Bildschirm gefunden".into());
    }
    let w = wunsch.trim().to_lowercase();
    let nummern: Vec<usize> = if w.is_empty() || w == "0" || w.contains("alle") || w.contains("beide") {
        (1..=schirme.len().min(4)).collect()
    } else {
        match nova_core::hand::bildschirm_finden(&w, &schirme) {
            Some(n) => vec![n],
            None => return Err(format!("Welchen Bildschirm? „{wunsch}“ kenne ich nicht. {}", nova_core::hand::bildschirme_text(&schirme))),
        }
    };
    let fotos = imp::bildschirme_jpeg(&nummern)?;
    Ok(nummern.iter().zip(fotos).map(|(nr, b)| (nova_core::hand::bildschirm_name(*nr, &schirme), b)).collect())
}
