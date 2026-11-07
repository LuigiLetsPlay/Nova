//! PC-Steuerung: Webseiten und freigegebene Programme öffnen, Wake-on-LAN, Herunterfahren.
//! Sicherheit: Nova startet nur Programme aus der Freigabeliste in den Einstellungen.

use super::{arg_i64, arg_str, tool, Plugin, ToolError};
use crate::settings::Settings;
use serde_json::{json, Value};
use std::net::UdpSocket;
use std::sync::{Arc, RwLock};

/// Abstraktion für Systemaufrufe, damit Tests nichts wirklich starten.
pub trait System: Send + Sync {
    fn open(&self, target: &str) -> std::io::Result<()>;
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<()>;
    fn send_udp_broadcast(&self, packet: &[u8]) -> std::io::Result<()>;
}

pub struct RealSystem;

impl System for RealSystem {
    fn open(&self, target: &str) -> std::io::Result<()> {
        open::that_detached(target)
    }

    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<()> {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args);
        if let Some(dir) = std::path::Path::new(program)
            .parent()
            .filter(|p| p.is_dir())
        {
            cmd.current_dir(dir); // manche Programme (z.B. OBS) brauchen ihren eigenen Ordner
        }
        cmd.spawn().map(|_| ())
    }

    fn send_udp_broadcast(&self, packet: &[u8]) -> std::io::Result<()> {
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_broadcast(true)?;
        socket.send_to(packet, "255.255.255.255:9")?;
        Ok(())
    }
}

pub fn magic_packet(mac: &str) -> Result<Vec<u8>, ToolError> {
    let hex: String = mac.chars().filter(|c| *c != ':' && *c != '-').collect();
    let valid =
        hex.len() == 12 && hex.chars().all(|c| c.is_ascii_hexdigit()) && mac.trim().len() == 17;
    if !valid {
        return Err(ToolError::new(format!("Ungültige MAC-Adresse: {mac}")));
    }
    let bytes: Vec<u8> = (0..6)
        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
        .collect();
    let mut packet = vec![0xFF; 6];
    for _ in 0..16 {
        packet.extend_from_slice(&bytes);
    }
    Ok(packet)
}

pub struct PcPlugin {
    pub settings: Arc<RwLock<Settings>>,
    pub system: Arc<dyn System>,
}

impl PcPlugin {
    fn apps(&self) -> std::collections::BTreeMap<String, String> {
        let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
        s.apps
            .iter()
            .map(|(k, v)| (k.to_lowercase(), v.clone()))
            .collect()
    }

    fn devices(&self) -> std::collections::BTreeMap<String, String> {
        let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
        s.devices
            .iter()
            .map(|(k, v)| (k.to_lowercase(), v.clone()))
            .collect()
    }
}

impl Plugin for PcPlugin {
    fn name(&self) -> &str {
        "pc"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "webseite_oeffnen",
                "Öffnet eine Webseite oder Suche im Standardbrowser.",
                json!({"url": {"type": "string", "description": "Vollständige URL mit https://"}}),
                &["url"],
            ),
            tool(
                "programm_starten",
                "Startet ein freigegebenes Programm (nur Namen aus der Freigabeliste).",
                json!({"name": {"type": "string"}}),
                &["name"],
            ),
            tool(
                "geraet_aufwecken",
                "Weckt ein Gerät im Heimnetz per Wake-on-LAN (Name aus der Geräteliste oder MAC-Adresse).",
                json!({"geraet": {"type": "string"}}),
                &["geraet"],
            ),
            tool(
                "pc_herunterfahren",
                "Fährt diesen PC herunter oder bricht das ab. NUR nach ausdrücklicher Bestätigung durch den Nutzer in \
                 diesem Gespräch.",
                json!({
                    "bestaetigt": {"type": "boolean", "description": "true nur, wenn der Nutzer es eben bestätigt hat"},
                    "verzoegerung_sekunden": {"type": "integer", "description": "Standard 30; nur auf seinen Wunsch länger"},
                    "abbrechen": {"type": "boolean"}
                }),
                &["bestaetigt"],
            ),
        ]
    }

    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        let io = |e: std::io::Error| ToolError::new(format!("Systemfehler: {e}"));
        match tool {
            "webseite_oeffnen" => {
                let url = arg_str(args, "url").unwrap_or("");
                let lower = url.to_lowercase();
                if !(lower.starts_with("https://") || lower.starts_with("http://")) {
                    return Err(ToolError::new("Nur http(s)-Adressen erlaubt."));
                }
                self.system.open(url).map_err(io)?;
                Ok(format!("Geöffnet: {url}"))
            }
            "programm_starten" => {
                let name = arg_str(args, "name").unwrap_or("").to_lowercase();
                let apps = self.apps();
                let Some(target) = apps.get(&name) else {
                    let list: Vec<_> = apps.keys().cloned().collect();
                    return Err(ToolError::new(format!(
                        "'{name}' ist nicht freigegeben. Freigegeben: {}. Der Nutzer kann es in den Einstellungen ergänzen.",
                        if list.is_empty() { "keine".to_string() } else { list.join(", ") }
                    )));
                };
                if std::path::Path::new(target).is_file() {
                    self.system.run(target, &[]).map_err(io)?;
                } else {
                    // z.B. "spotify:" oder "steam://..." – vom System öffnen lassen
                    self.system.open(target).map_err(io)?;
                }
                Ok(format!("{name} wird gestartet."))
            }
            "geraet_aufwecken" => {
                let dev = arg_str(args, "geraet").unwrap_or("");
                let mac = self
                    .devices()
                    .get(&dev.to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| dev.to_string());
                let packet = magic_packet(&mac)?;
                self.system.send_udp_broadcast(&packet).map_err(io)?;
                Ok(format!("Weckpaket an {dev} gesendet."))
            }
            "pc_herunterfahren" => {
                let windows = cfg!(windows);
                if args.get("abbrechen").and_then(Value::as_bool) == Some(true) {
                    if windows {
                        self.system.run("shutdown", &["/a"]).map_err(io)?;
                    } else {
                        self.system.run("shutdown", &["-c"]).map_err(io)?;
                    }
                    return Ok("Herunterfahren abgebrochen.".into());
                }
                if args.get("bestaetigt").and_then(Value::as_bool) != Some(true) {
                    return Err(ToolError::new(
                        "Nicht bestätigt. Frag den Nutzer zuerst, ob du wirklich herunterfahren sollst.",
                    ));
                }
                let delay = arg_i64(args, "verzoegerung_sekunden")
                    .unwrap_or(30)
                    .clamp(0, 86_400);
                if windows {
                    self.system
                        .run("shutdown", &["/s", "/t", &delay.to_string()])
                        .map_err(io)?;
                } else {
                    self.system
                        .run("shutdown", &["-h", &format!("+{}", (delay / 60).max(1))])
                        .map_err(io)?;
                }
                Ok(format!("PC fährt in {delay} Sekunden herunter."))
            }
            _ => Err(ToolError::new(format!("Unbekannt: {tool}"))),
        }
    }

    fn context(&self) -> String {
        let apps: Vec<_> = self.apps().into_keys().collect();
        let devices: Vec<_> = self.devices().into_keys().collect();
        let mut s = format!(
            "Freigegebene Programme: {}.",
            if apps.is_empty() {
                "keine".to_string()
            } else {
                apps.join(", ")
            }
        );
        if !devices.is_empty() {
            s.push_str(&format!(" Weckbare Geräte: {}.", devices.join(", ")));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);
    impl System for Fake {
        fn open(&self, t: &str) -> std::io::Result<()> {
            self.0.lock().unwrap().push(format!("open {t}"));
            Ok(())
        }
        fn run(&self, p: &str, a: &[&str]) -> std::io::Result<()> {
            self.0
                .lock()
                .unwrap()
                .push(format!("run {p} {}", a.join(" ")));
            Ok(())
        }
        fn send_udp_broadcast(&self, p: &[u8]) -> std::io::Result<()> {
            self.0.lock().unwrap().push(format!("wol {}", p.len()));
            Ok(())
        }
    }

    fn plugin() -> (PcPlugin, Arc<Fake>) {
        let mut s = Settings::default();
        s.apps.insert("Spotify".into(), "spotify:".into());
        s.devices
            .insert("server".into(), "AA:BB:CC:DD:EE:FF".into());
        let fake = Arc::new(Fake::default());
        (
            PcPlugin {
                settings: Arc::new(RwLock::new(s)),
                system: fake.clone(),
            },
            fake,
        )
    }

    #[test]
    fn only_whitelisted_apps_and_http() {
        let (p, fake) = plugin();
        assert!(p.context().contains("spotify"));
        p.handle("programm_starten", &json!({"name": "spotify"}))
            .unwrap();
        assert!(p
            .handle("programm_starten", &json!({"name": "cmd /c del"}))
            .is_err());
        assert!(p
            .handle("webseite_oeffnen", &json!({"url": "file:///C:/Windows"}))
            .is_err());
        p.handle("webseite_oeffnen", &json!({"url": "https://youtube.com"}))
            .unwrap();
        assert_eq!(
            *fake.0.lock().unwrap(),
            vec!["open spotify:", "open https://youtube.com"]
        );
    }

    #[test]
    fn shutdown_needs_confirmation() {
        let (p, fake) = plugin();
        assert!(p
            .handle("pc_herunterfahren", &json!({"bestaetigt": false}))
            .is_err());
        assert!(fake.0.lock().unwrap().is_empty());
        p.handle(
            "pc_herunterfahren",
            &json!({"bestaetigt": true, "verzoegerung_sekunden": 120}),
        )
        .unwrap();
        assert!(fake.0.lock().unwrap()[0].starts_with("run shutdown"));
    }

    #[test]
    fn wake_on_lan() {
        let (p, fake) = plugin();
        p.handle("geraet_aufwecken", &json!({"geraet": "Server"}))
            .unwrap();
        assert_eq!(fake.0.lock().unwrap()[0], "wol 102");
        assert!(p
            .handle("geraet_aufwecken", &json!({"geraet": "kaputt"}))
            .is_err());
        let pkt = magic_packet("aa-bb-cc-dd-ee-ff").unwrap();
        assert_eq!(&pkt[..6], &[0xFF; 6]);
        assert_eq!(pkt[6], 0xAA);
    }
}
