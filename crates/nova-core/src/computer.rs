//! Computer Use: Nova sieht den Bildschirm und bedient Maus und Tastatur.
//!
//! Claude bekommt das Werkzeugset `computer_toolset_20260801`. Seine Aufrufe kommen als `tool_use`-Blöcke mit
//! `toolset_name: "computer"` und werden hier an einen [`ComputerDriver`] weitergereicht. Der echte Treiber
//! (Screenshot + Eingaben unter Windows) steckt in der App, damit dieser Kern ohne Bildschirm testbar bleibt.

use serde_json::{json, Value};

pub const TOOLSET_NAME: &str = "computer";

/// Werkzeug-Eintrag für die Anfrage. Keine Bildschirmgröße nötig: Koordinaten beziehen sich auf die Screenshots.
pub fn toolset_definition() -> Value {
    json!({"type": "computer_toolset_20260801"})
}

#[derive(Debug, Clone, PartialEq)]
pub enum ComputerOutput {
    Text(String),
    Image {
        media_type: String,
        data_b64: String,
    },
}

impl ComputerOutput {
    pub fn to_content(&self) -> Value {
        match self {
            ComputerOutput::Text(t) => json!([{"type": "text", "text": t}]),
            ComputerOutput::Image {
                media_type,
                data_b64,
            } => json!([{
                "type": "image",
                "source": {"type": "base64", "media_type": media_type, "data": data_b64}
            }]),
        }
    }
}

pub trait ComputerDriver: Send + Sync {
    /// Nova übernimmt die Steuerung (z.B. eigenes Fenster minimieren, Stopp-Leiste zeigen).
    fn begin(&self) {}
    /// Steuerung beendet (Fenster zurückholen).
    fn end(&self) {}
    /// Führt eine Aktion aus (`screenshot`, `left_click`, `type`, ...).
    fn execute(&self, action: &str, input: &Value) -> Result<ComputerOutput, String>;
}

/// Umrechnung zwischen Screenshot-Koordinaten (verkleinert) und echtem Bildschirm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenMap {
    pub real_x: i32,
    pub real_y: i32,
    pub real_w: u32,
    pub real_h: u32,
    pub shot_w: u32,
    pub shot_h: u32,
}

/// Größte Screenshot-Kante. Kleinere Bilder = schneller und billiger; für Details gibt es zoom.
pub const SHOT_MAX_W: u32 = 1024;
pub const SHOT_MAX_H: u32 = 640;

impl ScreenMap {
    pub fn new(real_x: i32, real_y: i32, real_w: u32, real_h: u32) -> Self {
        let (shot_w, shot_h) = fit(real_w, real_h, SHOT_MAX_W, SHOT_MAX_H);
        Self {
            real_x,
            real_y,
            real_w,
            real_h,
            shot_w,
            shot_h,
        }
    }

    /// Nur ein Ausschnitt des Bildschirms (z. B. das vordere Fenster). Kleine Ausschnitte werden bis zum Doppelten
    /// vergrößert, damit das Modell Knöpfe und Schrift besser erkennt.
    pub fn ausschnitt(real_x: i32, real_y: i32, real_w: u32, real_h: u32) -> Self {
        let s = (SHOT_MAX_W as f64 / real_w.max(1) as f64).min(SHOT_MAX_H as f64 / real_h.max(1) as f64).min(2.0);
        Self {
            real_x,
            real_y,
            real_w,
            real_h,
            shot_w: ((real_w as f64 * s).round() as u32).max(1),
            shot_h: ((real_h as f64 * s).round() as u32).max(1),
        }
    }

    fn scale(&self) -> f64 {
        self.real_w as f64 / self.shot_w.max(1) as f64
    }

    /// Screenshot-Koordinate -> echte Bildschirmkoordinate.
    pub fn to_real(&self, x: f64, y: f64) -> (i32, i32) {
        let s = self.scale();
        let x = (x.clamp(0.0, self.shot_w as f64 - 1.0) * s).round() as i32;
        let y = (y.clamp(0.0, self.shot_h as f64 - 1.0) * s).round() as i32;
        (self.real_x + x, self.real_y + y)
    }

    /// Echte Koordinate -> Screenshot-Koordinate (für cursor_position).
    pub fn to_shot(&self, x: i32, y: i32) -> (i32, i32) {
        let s = self.scale();
        (
            ((x - self.real_x) as f64 / s).round() as i32,
            ((y - self.real_y) as f64 / s).round() as i32,
        )
    }

    /// Zoom-Bereich [x0,y0,x1,y1] in Screenshot-Koordinaten -> Ausschnitt im echten Bild (x, y, w, h).
    pub fn region_to_real(&self, region: &[f64]) -> Option<(u32, u32, u32, u32)> {
        if region.len() != 4 {
            return None;
        }
        let s = self.scale();
        let (x0, x1) = (region[0].min(region[2]), region[0].max(region[2]));
        let (y0, y1) = (region[1].min(region[3]), region[1].max(region[3]));
        let rx = (x0.max(0.0) * s) as u32;
        let ry = (y0.max(0.0) * s) as u32;
        let rw = ((x1 - x0) * s).round() as u32;
        let rh = ((y1 - y0) * s).round() as u32;
        let rw = rw.min(self.real_w.saturating_sub(rx));
        let rh = rh.min(self.real_h.saturating_sub(ry));
        (rw >= 4 && rh >= 4).then_some((rx, ry, rw, rh))
    }
}

/// Passt (w, h) in (max_w, max_h) ein, ohne zu vergrößern.
pub fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let s = (max_w as f64 / w.max(1) as f64)
        .min(max_h as f64 / h.max(1) as f64)
        .min(1.0);
    (
        ((w as f64 * s).round() as u32).max(1),
        ((h as f64 * s).round() as u32).max(1),
    )
}

pub fn coordinate(input: &Value, key: &str) -> Option<(f64, f64)> {
    let a = input.get(key)?.as_array()?;
    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
}

/// Eine Taste, unabhängig von der Eingabe-Bibliothek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Ctrl,
    Alt,
    Shift,
    Super,
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Insert,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    CapsLock,
    PrintScreen,
    F(u8),
    Char(char),
}

impl Key {
    pub fn is_modifier(self) -> bool {
        matches!(self, Key::Ctrl | Key::Alt | Key::Shift | Key::Super)
    }
}

/// Liest Tastennamen im xdotool-Stil ("Return", "ctrl+s", "alt+Tab", "a").
pub fn parse_key(name: &str) -> Option<Key> {
    let n = name.trim();
    let lower = n.to_lowercase();
    let key = match lower.as_str() {
        "ctrl" | "control" | "control_l" | "control_r" | "strg" => Key::Ctrl,
        "alt" | "alt_l" | "alt_r" | "option" => Key::Alt,
        "shift" | "shift_l" | "shift_r" => Key::Shift,
        "super" | "super_l" | "super_r" | "win" | "windows" | "meta" | "cmd" | "command" => {
            Key::Super
        }
        "return" | "enter" | "kp_enter" => Key::Enter,
        "tab" => Key::Tab,
        "escape" | "esc" => Key::Escape,
        "backspace" | "back_space" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "insert" => Key::Insert,
        "space" => Key::Space,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "page_up" | "pageup" | "prior" => Key::PageUp,
        "page_down" | "pagedown" | "next" => Key::PageDown,
        "caps_lock" | "capslock" => Key::CapsLock,
        "print" | "printscreen" => Key::PrintScreen,
        "minus" => Key::Char('-'),
        "plus" => Key::Char('+'),
        "period" => Key::Char('.'),
        "comma" => Key::Char(','),
        "slash" => Key::Char('/'),
        _ => {
            if let Some(num) = lower.strip_prefix('f').and_then(|d| d.parse::<u8>().ok()) {
                if (1..=24).contains(&num) {
                    return Some(Key::F(num));
                }
            }
            let mut chars = n.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c.to_ascii_lowercase()),
                _ => return None,
            }
        }
    };
    Some(key)
}

/// "ctrl+shift+t" -> [Ctrl, Shift, Char('t')]. Ein einzelnes "+" ist die Plus-Taste.
pub fn parse_combo(combo: &str) -> Result<Vec<Key>, String> {
    let combo = combo.trim();
    if combo == "+" {
        return Ok(vec![Key::Char('+')]);
    }
    let parts: Vec<&str> = if let Some(stripped) = combo.strip_suffix("++") {
        stripped.split('+').chain(std::iter::once("+")).collect()
    } else {
        combo.split('+').collect()
    };
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| {
            if p == "+" {
                Some(Key::Char('+'))
            } else {
                parse_key(p)
            }
            .ok_or_else(|| format!("Unbekannte Taste: {p}"))
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|keys| {
            if keys.is_empty() {
                Err("Keine Taste angegeben".into())
            } else {
                Ok(keys)
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_and_maps() {
        let m = ScreenMap::new(0, 0, 2048, 1152);
        assert_eq!((m.shot_w, m.shot_h), (1024, 576));
        assert_eq!(m.to_real(640.0, 360.0), (1280, 720));
        assert_eq!(m.to_shot(1280, 720), (640, 360));
        // außerhalb wird an den Rand geklemmt
        assert_eq!(m.to_real(5000.0, -3.0), (2046, 0));
        let small = ScreenMap::new(100, 0, 800, 600);
        assert_eq!((small.shot_w, small.shot_h), (800, 600));
        assert_eq!(small.to_real(10.0, 10.0), (110, 10));
        assert_eq!(
            m.region_to_real(&[100.0, 100.0, 200.0, 150.0]),
            Some((200, 200, 200, 100))
        );
        assert_eq!(m.region_to_real(&[1.0, 1.0, 1.0, 1.0]), None);
    }

    #[test]
    fn parses_keys() {
        assert_eq!(
            parse_combo("ctrl+s").unwrap(),
            vec![Key::Ctrl, Key::Char('s')]
        );
        assert_eq!(parse_combo("Return").unwrap(), vec![Key::Enter]);
        assert_eq!(parse_combo("alt+Tab").unwrap(), vec![Key::Alt, Key::Tab]);
        assert_eq!(
            parse_combo("ctrl++").unwrap(),
            vec![Key::Ctrl, Key::Char('+')]
        );
        assert_eq!(parse_combo("F5").unwrap(), vec![Key::F(5)]);
        assert_eq!(parse_combo("super").unwrap(), vec![Key::Super]);
        assert!(parse_combo("hyperdrive").is_err());
    }

    #[test]
    fn content_shapes() {
        let img = ComputerOutput::Image {
            media_type: "image/jpeg".into(),
            data_b64: "AAA".into(),
        }
        .to_content();
        assert_eq!(img[0]["source"]["media_type"], "image/jpeg");
        assert_eq!(
            ComputerOutput::Text("OK".into()).to_content()[0]["text"],
            "OK"
        );
    }
}
