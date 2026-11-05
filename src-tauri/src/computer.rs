//! Computer Use unter Windows: Screenshot (xcap), Maus und Tastatur (enigo).
//!
//! Während Nova steuert, wird sein Fenster minimiert und oben eine kleine Leiste „Nova steuert deinen PC – Esc
//! stoppt“ eingeblendet. Die Leiste ist für Screenshots unsichtbar. Esc (echte Taste) stoppt sofort.

use nova_core::computer::{ComputerDriver, ComputerOutput};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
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
}

impl Control {
    fn show_bar(&self, show: bool) {
        if let Some(bar) = self.app.get_webview_window("control") {
            if show {
                if let Ok(Some(m)) = bar.primary_monitor() {
                    let scale = m.scale_factor();
                    let width = 420.0;
                    let x = m.position().x as f64 / scale + (m.size().width as f64 / scale - width) / 2.0;
                    let _ = bar.set_position(tauri::LogicalPosition::new(x, m.position().y as f64 / scale + 10.0));
                }
                let _ = bar.show();
            } else {
                let _ = bar.hide();
            }
        }
    }
}

impl ComputerDriver for Control {
    fn begin(&self) {
        self.active.store(true, Ordering::SeqCst);
        let _ = self.app.emit("nova-control", true);
        if let Some(main) = self.app.get_webview_window("main") {
            let _ = main.minimize();
        }
        self.show_bar(true);
        imp::watch_escape(self.active.clone(), self.stop.clone(), self.own_escape.clone(), self.app.clone());
        // Minimier-Animation abwarten, sonst ist Novas Fenster noch auf dem ersten Screenshot
        std::thread::sleep(std::time::Duration::from_millis(450));
    }

    fn end(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.show_bar(false);
        if let Some(main) = self.app.get_webview_window("main") {
            let _ = main.unminimize();
            let _ = main.show();
            let _ = main.set_focus();
        }
        let _ = self.app.emit("nova-control", false);
    }

    fn execute(&self, action: &str, input: &Value) -> Result<ComputerOutput, String> {
        imp::execute(self, action, input)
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

    fn primary() -> Result<Monitor, String> {
        let all = Monitor::all().map_err(|e| format!("Bildschirm nicht gefunden: {e}"))?;
        let mut first = None;
        for m in all {
            if m.is_primary().unwrap_or(false) {
                return Ok(m);
            }
            first.get_or_insert(m);
        }
        first.ok_or_else(|| "Kein Bildschirm gefunden".into())
    }

    fn screen_map(m: &Monitor) -> Result<ScreenMap, String> {
        let e = |e: xcap::XCapError| e.to_string();
        Ok(ScreenMap::new(m.x().map_err(e)?, m.y().map_err(e)?, m.width().map_err(e)?, m.height().map_err(e)?))
    }

    fn capture() -> Result<(RgbaImage, ScreenMap), String> {
        let m = primary()?;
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
                let (img, map) = capture()?;
                return encode(img, map.shot_w, map.shot_h);
            }
            "zoom" => {
                let (img, map) = capture()?;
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
            "wait" => {
                let until = std::time::Instant::now() + secs(input, 30.0);
                while std::time::Instant::now() < until && !c.stop.load(Ordering::SeqCst) {
                    pause(100);
                }
                return ok();
            }
            _ => {}
        }

        let map = screen_map(&primary()?)?;
        let mut enigo = Enigo::new(&enigo::Settings::default()).map_err(err)?;
        let move_to = |enigo: &mut Enigo, key: &str| -> Result<(), String> {
            if let Some((x, y)) = coordinate(input, key) {
                let (rx, ry) = map.to_real(x, y);
                enigo.move_mouse(rx, ry, Coordinate::Abs).map_err(err)?;
                pause(40);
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
        pause(120); // der Oberfläche kurz Zeit zum Reagieren geben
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
}
