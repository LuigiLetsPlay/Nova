// Unter Windows kein zusätzliches Konsolenfenster im Release-Build
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod begleiter;
mod computer;
mod desktop;
mod finanz;
mod hand;
mod herzschlag;
mod hintergrund;
mod laufwerk;
mod leerlauf;
mod medien;
mod mikro;
mod nachpruefung;
mod pcsetup;
mod schnell;
mod stand;
mod stream;
mod welt;

use base64::Engine;
use chrono::{Duration, Local};
use nova_core::brain::{HttpTransport, GREETING};
use nova_core::calendar::{Calendar, NewEvent, Occurrence};
use nova_core::db::Db;
use nova_core::memory::{Fact, Memory};
use nova_core::scheduler::{Notice, Scheduler};
use nova_core::settings::{PublicSettings, Settings};
use nova_core::tools::display::{BoardEvent, Emit};
use nova_core::tools::{
    calendar::CalendarPlugin, discord::DiscordPlugin, lists::ListsPlugin, discord::HttpDiscord, display::DisplayPlugin, memory::MemoryPlugin,
    pc::PcPlugin, pc::RealSystem, selfedit, selfedit::SelfEditPlugin, skills, skills::SkillsPlugin, Registry,
};
use nova_core::handy::{self, Device, Handy, HandyPlugin};
use nova_core::link::{self, Link, LinkHost};
use nova_core::{voice, voiceprint, wakeword, Brain};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

/// Dateien der eingebauten Oberfläche, die Nova selbst umschreiben darf.
const UI_FILES: [&str; 3] = ["index.html", "style.css", "app.js"];
/// Was die Oberfläche laden darf: eigene Dateien, das Echtzeit-Gespräch (Google), Karten (Google, Esri) und Schriften.
const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' https://maps.googleapis.com https://maps.gstatic.com; \
style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; img-src 'self' data: blob: https:; media-src 'self' blob: data:; \
font-src 'self' https://fonts.gstatic.com; worker-src 'self' blob:; \
connect-src 'self' ipc: http://ipc.localhost wss://generativelanguage.googleapis.com https://*.googleapis.com https://*.gstatic.com \
https://server.arcgisonline.com https://services.arcgisonline.com; frame-src https://www.google.com https://maps.google.com";

/// Mitgelieferte Dateien in Unterordnern (Modelle fürs Ohr, Karten-Bibliothek): nie veränderbar, nur aus dem Programm.
fn ist_beigabe(pfad: &str) -> bool {
    (pfad.starts_with("ohr/") || pfad.starts_with("vendor/"))
        && pfad.len() <= 240
        && !pfad.contains("..")
        && !pfad.contains("//")
        && pfad.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '@'))
}

fn mime_von(datei: &str) -> &'static str {
    match datei.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "xml" => "application/xml",
        _ => "application/octet-stream",
    }
}

/// Novas Oberfläche kommt über ein eigenes Protokoll: aus dem App-Ordner, wenn Nova sie verändert hat, sonst das Original.
fn ui_url() -> tauri::Url {
    let url = if cfg!(windows) { "http://nova.localhost/index.html" } else { "nova://localhost/index.html" };
    url.parse().expect("gültige URL")
}

fn bundled_ui_url() -> tauri::Url {
    let url = if cfg!(windows) { "http://tauri.localhost/index.html" } else { "tauri://localhost/index.html" };
    url.parse().expect("gültige URL")
}

struct AppState {
    settings: Arc<RwLock<Settings>>,
    settings_path: PathBuf,
    memory: Memory,
    calendar: Calendar,
    brain: Arc<Brain>,
    busy: Arc<AtomicBool>,
    data_dir: PathBuf,
    /// Nova steuert gerade den PC
    control_active: Arc<AtomicBool>,
    /// Die Oberfläche hat sich gemeldet (sonst Rückfall aufs Original)
    ui_ready: Arc<AtomicBool>,
    ui_fallback: Arc<AtomicBool>,
    /// Lebt Nova gerade auf dem Handy?
    handy: Arc<Handy>,
    /// Verbindung zur Nova-App auf dem Handy
    link: Arc<Link>,
    /// Wer spricht? (seine Stimme, bekannte Personen)
    voices: Arc<voiceprint::Voices>,
    /// Schnelle PC-Steuerung direkt aus dem Live-Gespräch
    hand: Arc<hand::Hand>,
}

/// Die Handy-App holt Nova zu sich, schickt ihn zurück oder gibt Aufträge für den PC.
struct PhoneHost {
    app: tauri::AppHandle,
}

#[async_trait::async_trait]
impl LinkHost for PhoneHost {
    fn location(&self) -> Device {
        self.app.state::<AppState>().handy.device()
    }

    fn since(&self) -> i64 {
        self.app.state::<AppState>().handy.since()
    }

    async fn switch(&self, to: Device) -> String {
        let state = self.app.state::<AppState>();
        state.handy.set_location(to);
        let _ = self.app.emit("nova-location", if to == Device::Handy { "handy" } else { "pc" });
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || place_home(&app));
        if to == Device::Pc { "Bin wieder am PC.".into() } else { "Bin auf deinem Handy.".into() }
    }

    async fn ask(&self, text: &str) -> String {
        self.app.state::<AppState>().brain.ask(text, true).await
    }

    fn tool_definitions(&self) -> Vec<serde_json::Value> {
        self.app.state::<AppState>().brain.registry().definitions()
    }

    async fn tool(&self, name: &str, args: &serde_json::Value) -> (String, bool) {
        let brain = self.app.state::<AppState>().brain.clone();
        brain.registry().call(name, args).await
    }

    fn calendar(&self, days: i64) -> serde_json::Value {
        let state = self.app.state::<AppState>();
        let list = state.calendar.upcoming(Local::now().naive_local(), days).unwrap_or_default();
        serde_json::to_value(list).unwrap_or_default()
    }

    /// Handy-Steuerung: Ansage vom Handy (neue Nachricht, Ergebnis eines Handy-Auftrags) als Hinweis-Karte + Stimme
    fn phone_notice(&self, text: &str) {
        let _ = self.app.emit("nova-notice", Notice { kind: "handy".into(), text: text.to_string() });
    }

    fn pair_request(&self, device: &str, pruefzahl: &str) {
        let _ = self.app.emit("nova-pair-request", serde_json::json!({"geraet": device, "zahl": pruefzahl}));
    }
}

/// Tray-Symbol: Nova zeigen (holt ihn auch vom Handy zurück) oder ganz beenden.
fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let show = MenuItem::with_id(app, "zeigen", "Nova zeigen", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "beenden", "Nova beenden", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("nova").tooltip("Nova").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, event| match event.id.as_ref() {
        "zeigen" => bring_home(app.clone()),
        "beenden" => quit_nova(app.clone()),
        _ => {}
    })
    .on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
            bring_home(tray.app_handle().clone());
        }
    })
    .build(app)?;
    Ok(())
}

fn bring_home(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let on_handy = app.state::<AppState>().handy.device() == Device::Handy;
        if on_handy {
            switch_to(&app, Device::Pc).await;
        } else {
            let a = app.clone();
            let _ = app.run_on_main_thread(move || place_home(&a));
        }
    });
}

fn quit_nova(app: tauri::AppHandle) {
    let _ = app.emit("nova-closing", ());
    tauri::async_runtime::spawn(async move {
        let brain = app.state::<AppState>().brain.clone();
        brain.stop();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(25), brain.consolidate()).await;
        app.exit(0);
    });
}

/// Firewall + Wake-on-LAN noch einmal einrichten (Einstellungen → Handy).
#[tauri::command]
fn pc_setup(state: State<'_, AppState>) -> CmdResult<()> {
    pcsetup::run_setup(&state.data_dir)
}

/// Nach dem Einschalten automatisch anmelden (er tippt sein Passwort im Microsoft-Werkzeug selbst ein).
#[tauri::command]
fn autologon_setup(state: State<'_, AppState>) -> CmdResult<()> {
    pcsetup::setup_autologon(&state.data_dir)
}

/// Ist Claude Code (für sein Claude-Abo) eingerichtet? "bereit", "anmelden" oder "fehlt".
#[tauri::command]
async fn claude_status() -> String {
    nova_core::abo::ClaudeCli::status().await.to_string()
}

/// Ist Codex (für sein ChatGPT-Abo) eingerichtet? "bereit", "anmelden" oder "fehlt".
#[tauri::command]
async fn chatgpt_status() -> String {
    nova_core::abo::CodexCli::status().await.to_string()
}

/// Codex installieren bzw. mit seinem ChatGPT-Konto anmelden (öffnet ein Fenster).
#[tauri::command]
fn chatgpt_einrichten() -> CmdResult<()> {
    pcsetup::chatgpt_einrichten()
}

/// Claude Code installieren bzw. mit seinem Abo anmelden (öffnet ein Fenster, er meldet sich selbst an).
#[tauri::command]
fn claude_einrichten() -> CmdResult<()> {
    pcsetup::claude_einrichten()
}

/// Code zum Koppeln der Nova-App (Einstellungen → Handy).
#[tauri::command]
fn pair_phone(state: State<'_, AppState>) -> String {
    state.link.start_pairing()
}

/// Novas Wache: letzte Warnungen, gesperrte IPs, Sicherheitssperre (für die Einstellungen).
#[tauri::command]
fn security_status() -> serde_json::Value {
    nova_core::wache::wache().status(30)
}

/// Sicherheitssperre aufheben – geht absichtlich nur hier, mit einem Klick in der PC-Oberfläche.
#[tauri::command]
fn security_unlock() -> serde_json::Value {
    nova_core::wache::wache().unlock();
    nova_core::wache::wache().status(30)
}

/// Sicherheitssperre per Knopf einschalten.
#[tauri::command]
fn security_lock() -> serde_json::Value {
    nova_core::wache::wache().lockdown("am PC eingeschaltet");
    nova_core::wache::wache().status(30)
}

/// Er erlaubt (oder nicht), dass sich das Handy ohne Code koppelt.
#[tauri::command]
fn pair_answer(state: State<'_, AppState>, allow: bool) -> bool {
    state.link.answer_request(allow)
}

/// Novas Zuhause am PC: klein in der linken oberen Ecke des gewählten Bildschirms, immer im Vordergrund –
/// oder als normales Fenster. Lebt er auf dem Handy, ist das Fenster weg.
fn place_home(app: &tauri::AppHandle) {
    let Some(main) = app.get_webview_window("main") else { return };
    let state = app.state::<AppState>();
    if state.handy.device() == Device::Handy {
        // erst die Abschieds-Animation in der Oberfläche, dann weg
        let main = main.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(750));
            let _ = main.hide();
        });
        return;
    }
    let s = state.settings();
    if s.begleiter {
        // Kein Fenster: kleiner Kopf mit Augen unten links (verschiebbar), Sprechblase daneben
        begleiter::einrichten(app, s.begleiter_pos);
        return;
    }
    begleiter::ausschalten(app);
    let _ = main.set_always_on_top(s.corner);
    let _ = main.set_decorations(!s.corner);
    if s.corner {
        let mons = desktop::monitors();
        let idx = (s.corner_monitor as usize).saturating_sub(1);
        let scale = main.scale_factor().unwrap_or(1.0);
        let _ = main.set_min_size(Some(tauri::LogicalSize::new(300.0, 360.0)));
        let _ = main.set_size(tauri::LogicalSize::new(340.0, 440.0));
        let margin = (16.0 * scale) as i32;
        // In der unteren rechten Ecke des langen Bildschirms (der wird am wenigsten benutzt); gibt es keinen, oben links wie bisher
        let wide = if s.home_place == "ecke" { None } else { desktop::widest(&mons).or_else(|| mons.get(2)) };
        if let Some(m) = wide {
            let (w, h) = ((340.0 * scale) as i32, (440.0 * scale) as i32);
            // rechts anlegen, mit Abstand zum Rand und zur Taskleiste
            let x = m.x + m.width as i32 - w - margin;
            let y = m.y + m.height as i32 - h - (56.0 * scale) as i32;
            let _ = main.set_position(tauri::PhysicalPosition::new(x, y));
        } else if let Some(m) = mons.get(idx).or_else(|| mons.iter().find(|m| m.primary)) {
            let _ = main.set_position(tauri::PhysicalPosition::new(m.x + margin, m.y + margin));
        }
    } else {
        let _ = main.set_min_size(Some(tauri::LogicalSize::new(820.0, 560.0)));
        let _ = main.set_size(tauri::LogicalSize::new(1180.0, 760.0));
        let _ = main.center();
    }
    let _ = main.show();
}

/// Zwischen „klein in der Ecke“ und großem Fenster umschalten.
#[tauri::command]
fn toggle_corner(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<bool> {
    let mut s = state.settings();
    s.corner = !s.corner;
    s.save(&state.settings_path).map_err(err)?;
    *state.settings.write().unwrap_or_else(|e| e.into_inner()) = s.clone();
    place_home(&app);
    Ok(s.corner)
}

const AWAY: &str = "Ich bin gerade auf deinem Handy. Sag „Nova switch PC“, dann komme ich zurück.";

/// „Nova switch Handy/PC“ – ohne Claude, kostet keine Tokens.
async fn switch_to(app: &tauri::AppHandle, device: Device) -> String {
    let state = app.state::<AppState>();
    match device {
        Device::Handy => match state.handy.go_handy().await {
            Ok(r) => {
                let _ = app.emit("nova-location", "handy");
                place_home(app);
                if state.handy.app_mode() {
                    watch_arrival(app.clone());
                }
                r
            }
            Err(e) => e.0,
        },
        Device::Pc => {
            state.handy.go_pc().await;
            let _ = app.emit("nova-location", "pc");
            place_home(app);
            "Bin wieder da.".into()
        }
    }
}

/// Nach „switch Handy“: Meldet die App nicht innerhalb von drei Minuten, dass Nova dort angekommen ist, kommt er an
/// den PC zurück und sagt, woran es liegen kann. So ist Nova nie „nirgends“.
fn watch_arrival(app: tauri::AppHandle) {
    let started = std::time::Instant::now();
    tauri::async_runtime::spawn(async move {
        for _ in 0..180 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let state = app.state::<AppState>();
            if state.handy.device() != Device::Handy || state.link.arrived_since(started) {
                return;
            }
        }
        // wie switch_to(Pc), nur ohne Rückruf hierher
        app.state::<AppState>().handy.go_pc().await;
        let _ = app.emit("nova-location", "pc");
        place_home(&app);
        let hello = "Ich bin wieder am PC.";
        let _ = app.emit(
            "nova-notice",
            Notice {
                kind: "gedanke".into(),
                text: format!(
                    "Auf dem Handy ist Nova nicht aufgetaucht. Öffne die Nova-App einmal und schau oben, was dort fehlt \
                     (meist „Akku nicht einschränken“). {hello}"
                ),
            },
        );
    });
}

impl AppState {
    fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Ordner des Notizbuchs (Obsidian-Tresor)
    fn notizbuch_ordner(&self) -> PathBuf {
        nova_core::tools::notizbuch::ordner_aus(&self.settings().extra_text("notizbuch_ordner"), &herzschlag::standard_ordner(&self.data_dir))
    }
}

/// Öffnet das Notizbuch in Obsidian (falls installiert), sonst im Explorer.
#[tauri::command]
fn notizbuch_oeffnen(state: State<'_, AppState>) -> CmdResult<String> {
    let ordner = state.notizbuch_ordner();
    nova_core::tools::notizbuch::einrichten(&ordner).map_err(err)?;
    let pfad = ordner.to_string_lossy().to_string();
    let obsidian = format!("obsidian://open?path={}", urlencoding_einfach(&pfad));
    if obsidian_installiert() && open::that(&obsidian).is_ok() {
        return Ok(format!("In Obsidian geöffnet: {pfad}"));
    }
    open::that(&ordner).map_err(err)?;
    Ok(format!("Ordner geöffnet: {pfad} (in Obsidian: „Ordner als Tresor öffnen“ und diesen Ordner wählen)"))
}

fn obsidian_installiert() -> bool {
    std::env::var_os("LOCALAPPDATA").is_some_and(|d| PathBuf::from(d).join("Programs").join("Obsidian").join("Obsidian.exe").exists())
        || std::env::var_os("APPDATA").is_some_and(|d| PathBuf::from(d).join("obsidian").exists())
}

fn urlencoding_einfach(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
async fn ask(app: tauri::AppHandle, state: State<'_, AppState>, text: String, haende: Option<bool>) -> CmdResult<String> {
    if let Some(device) = handy::switch_command(&text) {
        return Ok(switch_to(&app, device).await);
    }
    if state.handy.device() == Device::Handy {
        return Ok(AWAY.into());
    }
    // `haende` = der Auftrag kommt aus dem Live-Gespräch, das Maus und Tastatur selbst bedient: Dann nimmt das Gehirn
    // den Bildschirm nicht (kein Abo mit Bildschirmsteuerung, Nova verschwindet nicht)
    let ab = std::time::Instant::now();
    let sek = |ab: &std::time::Instant| format!("{:.1}", ab.elapsed().as_secs_f32()).replace('.', ",");
    let antwort = if haende == Some(true) { state.brain.ask_mit_haenden(&text, true).await } else { state.brain.ask(&text, true).await };
    if haende == Some(true) && antwort.trim_start().starts_with("HAENDE:") {
        schnell::protokoll("werkzeug", &format!("Gehirn: gibt nach {} s an die Hände des Live-Gesprächs zurück (kein Abo, Nova bleibt sichtbar)", sek(&ab)));
    }
    // Ein Auftrag aus dem Live-Gespräch (nur das gibt `haende` mit): aufschreiben, womit die zweite KI ihre Zeit
    // verbracht hat – so sieht man im Protokoll, welche Stelle bremst.
    if haende.is_some() {
        let spur = state.brain.spur_nehmen();
        schnell::protokoll("werkzeug", &format!("Tempo Gehirn: {} s{}", sek(&ab), if spur.is_empty() { String::new() } else { format!(" – {spur}") }));
    }
    Ok(antwort)
}

/// Die Werkzeuge, die das Live-Modell selbst aufrufen darf (Gedächtnis, Kalender, Listen, Notizbuch, Discord,
/// Finanzen, Musik) – fertig als Gemini-Funktionsdeklarationen.
#[tauri::command]
fn live_werkzeuge(state: State<'_, AppState>) -> Vec<serde_json::Value> {
    state.brain.live_werkzeuge()
}

/// Das Live-Modell ruft eins dieser Werkzeuge direkt auf: kein zweites Modell dazwischen, die Wache gilt trotzdem.
/// `neu` = er hat eben selbst einen neuen Satz gesagt.
#[tauri::command]
async fn werkzeug_direkt(state: State<'_, AppState>, name: String, eingabe: serde_json::Value, neu: bool) -> CmdResult<String> {
    if state.handy.device() == Device::Handy {
        return Ok(AWAY.into());
    }
    let start = std::time::Instant::now();
    let (text, fehler) = state.brain.werkzeug_direkt(&name, &eingabe, neu).await;
    schnell::protokoll(
        "werkzeug",
        &format!("{name} direkt vom Live-Modell, {} ms{}", start.elapsed().as_millis(), if fehler { " – ging nicht" } else { "" }),
    );
    Ok(if fehler { format!("Ging nicht: {text}") } else { text })
}

/// Ist das ein „switch“-Befehl? ("handy" / "pc" / null) – damit Nova sofort „bis gleich“ sagen kann.
#[tauri::command]
fn switch_target(text: String) -> Option<&'static str> {
    handy::switch_command(&text).map(|d| if d == Device::Handy { "handy" } else { "pc" })
}

#[tauri::command]
async fn greet(state: State<'_, AppState>) -> CmdResult<String> {
    if state.handy.device() == Device::Handy {
        return Ok(String::new());
    }
    Ok(state.brain.ask(GREETING, false).await)
}

#[tauri::command]
fn get_location(state: State<'_, AppState>) -> &'static str {
    match state.handy.device() {
        Device::Handy => "handy",
        Device::Pc => "pc",
    }
}

/// Solange Nova auf dem Handy lebt: alle 3 Sekunden neue Nachrichten holen und beantworten.
fn start_handy_loop(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Wie lange die Nova-App schon schweigt, während Nova angeblich auf dem Handy lebt
        let mut silent_since: Option<std::time::Instant> = None;
        let started = std::time::Instant::now();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let state = app.state::<AppState>();
            if state.handy.device() != Device::Handy {
                silent_since = None;
                continue;
            }
            if state.handy.app_mode() {
                // Nur direkt nach dem PC-Start: Meldet sich das Handy gar nicht (Akku leer?), kommt Nova an den PC
                // zurück, statt nirgends zu sein. Später darf das Handy unterwegs sein (Fernverbindung); zurückholen
                // geht dann übers Tray-Symbol.
                if state.link.phone_alive() || started.elapsed() > std::time::Duration::from_secs(300) {
                    silent_since = None;
                } else if silent_since.get_or_insert_with(std::time::Instant::now).elapsed()
                    > std::time::Duration::from_secs(120)
                {
                    silent_since = None;
                    let hello = switch_to(&app, Device::Pc).await;
                    let _ = app.emit("nova-notice", Notice { kind: "gedanke".into(), text: format!("Dein Handy meldet sich nicht. {hello}") });
                }
                continue;
            }
            let incoming = match state.handy.poll().await {
                Ok(list) => list,
                Err(e) => {
                    log::warn!("Handy: {}", e.0);
                    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                    continue;
                }
            };
            for msg in incoming {
                let mut text = msg.text.trim().to_string();
                if let Some(url) = &msg.audio_url {
                    let heard = match handy::fetch_audio(url).await {
                        Ok(audio) => voice::transcribe_any(&state.settings(), audio, &msg.audio_mime, None).await.map_err(|e| e.to_string()),
                        Err(e) => Err(e.0),
                    };
                    match heard {
                        Ok(t) => text = format!("{text} {t}").trim().to_string(),
                        Err(e) => {
                            let _ = state.handy.send(&format!("Deine Sprachnachricht konnte ich nicht verstehen ({e}).")).await;
                            continue;
                        }
                    }
                }
                if text.is_empty() {
                    continue;
                }
                if handy::switch_command(&text) == Some(Device::Pc) {
                    let hello = switch_to(&app, Device::Pc).await;
                    let _ = app.emit("nova-notice", Notice { kind: "gedanke".into(), text: hello });
                    break;
                }
                let reply = state.brain.ask(&text, true).await;
                if !reply.trim().is_empty() {
                    if let Err(e) = state.handy.send(&reply).await {
                        log::warn!("Handy senden: {}", e.0);
                    }
                }
            }
        }
    });
}

#[tauri::command]
async fn new_conversation(state: State<'_, AppState>) -> CmdResult<()> {
    state.brain.reset().await;
    Ok(())
}

/// Gibt MP3 als Base64 zurück. Fehler -> die Oberfläche nutzt die Windows-Stimme.
#[tauri::command]
async fn speak(state: State<'_, AppState>, text: String, free_only: Option<bool>, vorrat: Option<bool>) -> CmdResult<serde_json::Value> {
    let s = state.settings();
    let free = free_only.unwrap_or(false) || s.voice_engine == "kostenlos";
    // Vorab vertonte Füllsätze nicht über das knappe Google-Kontingent
    let (audio, mime) = voice::speak_any_opts(&s, &text, free, !vorrat.unwrap_or(false)).await.map_err(err)?;
    Ok(serde_json::json!({"b64": base64::engine::general_purpose::STANDARD.encode(audio), "mime": mime}))
}

#[tauri::command]
async fn transcribe(state: State<'_, AppState>, audio_b64: String, mime: String, pcm_b64: Option<String>) -> CmdResult<String> {
    let audio = base64::engine::general_purpose::STANDARD.decode(audio_b64).map_err(err)?;
    let pcm = pcm_b64.filter(|p| !p.is_empty()).map(|p| pcm_from_b64(&p)).transpose()?;
    voice::transcribe_any(&state.settings(), audio, &mime, pcm).await.map_err(err)
}

#[tauri::command]
fn check_wake(state: State<'_, AppState>, text: String) -> Option<String> {
    wakeword::split_wake_word(&text, &state.settings().wake_word)
}

/// Gehörten Satz prüfen: Weckwort, und redet er wirklich mit Nova? None = nicht reagieren.
#[tauri::command]
async fn hear(state: State<'_, AppState>, text: String, followup: bool, last_reply: String) -> CmdResult<Option<String>> {
    Ok(nova_core::angesprochen::hear(&state.settings(), &text, followup, &last_reply).await)
}

fn pcm_from_b64(b64: &str) -> CmdResult<Vec<i16>> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(err)?;
    Ok(bytes.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect())
}

fn voice_profile(state: &AppState) -> Option<voiceprint::Profile> {
    state.voices.profile()
}

/// Wer spricht? {wer: ich | gast | fremd, name}. Ist die Stimmerkennung aus, immer „ich“.
/// `emb` = Stimm-Fingerabdruck aus der Oberfläche (falls das Modell dort geladen ist).
#[tauri::command]
fn voice_check(state: State<'_, AppState>, pcm_b64: String, emb: Option<Vec<f64>>) -> CmdResult<serde_json::Value> {
    if !state.settings().voice_lock {
        return Ok(serde_json::json!({"wer": "ich"}));
    }
    let pcm = pcm_from_b64(&pcm_b64)?;
    let (who, d, nah) = state.voices.identify_mit(&pcm, emb.as_deref());
    log::info!("Stimme: Abstand {d:.2} -> {who:?}");
    Ok(match who {
        voiceprint::Who::Owner => serde_json::json!({"wer": "ich"}),
        voiceprint::Who::Guest(n) => serde_json::json!({"wer": "gast", "name": n}),
        // nah: knapp daneben (kurzer Satz, Nebengeräusch) – im laufenden Gespräch ist das wohl doch er
        voiceprint::Who::Unknown => serde_json::json!({"wer": "fremd", "nah": nah}),
    })
}

/// Tonfall seines Satzes messen (laut, schnell, müde …); der Hinweis geht mit seiner nächsten Frage an Nova
#[tauri::command]
fn tonfall(state: State<'_, AppState>, pcm_b64: String, text: String) -> CmdResult<String> {
    let pcm = pcm_from_b64(&pcm_b64)?;
    let h = nova_core::tonfall::pruefen(&state.memory, &pcm, &text);
    if !h.is_empty() {
        log::info!("Tonfall: {}", h.trim());
    }
    nova_core::tonfall::setzen(h.clone());
    Ok(h)
}

/// Jemand anderes spricht Nova an (bekannte Person oder fremde Stimme)
#[tauri::command]
async fn ask_guest(state: State<'_, AppState>, text: String, name: Option<String>) -> CmdResult<String> {
    if state.handy.device() == Device::Handy {
        return Ok(String::new());
    }
    // Fremde Stimme: die Namen der Leute, die Nova schon kennt (falls „wir kennen uns doch“)
    let about = match name.as_deref() {
        Some(n) => state.voices.about(n),
        None => state.voices.people().into_iter().map(|p| p.name).collect::<Vec<_>>().join(", "),
    };
    Ok(state.brain.ask_guest(&text, name.as_deref(), &about).await)
}

/// Merkmale eines Einlern-Satzes (None = zu kurz, nochmal sprechen)
#[tauri::command]
fn voice_features(pcm_b64: String) -> CmdResult<Option<Vec<f64>>> {
    Ok(voiceprint::features(&pcm_from_b64(&pcm_b64)?))
}

/// Aus den Einlern-Sätzen den Abdruck bauen und das Stimmschloss einschalten.
#[tauri::command]
fn voice_enroll(state: State<'_, AppState>, samples: Vec<Vec<f64>>, embs: Option<Vec<Vec<f64>>>) -> CmdResult<PublicSettings> {
    state.voices.enroll(&samples).ok_or("Mindestens drei Sätze nötig.")?;
    // Stimm-Fingerabdrücke (falls die Oberfläche sie mitliefert): machen die Erkennung deutlich sicherer
    if let Some(e) = embs {
        state.voices.emb_einlernen(&e);
    }
    let mut s = state.settings();
    s.voice_lock = true;
    s.save(&state.settings_path).map_err(err)?;
    *state.settings.write().unwrap_or_else(|e| e.into_inner()) = s.clone();
    Ok(s.public())
}

#[tauri::command]
fn voice_enrolled(state: State<'_, AppState>) -> bool {
    voice_profile(&state).is_some()
}

/// ElevenLabs-Schlüssel prüfen (der eingetippte oder, falls leer, der gespeicherte)
#[tauri::command]
async fn check_voice_key(state: State<'_, AppState>, key: Option<String>) -> CmdResult<String> {
    let key = key.filter(|k| !k.trim().is_empty()).unwrap_or_else(|| state.settings().elevenlabs_api_key);
    Ok(voice::check_eleven_key(&key).await)
}

/// Stand der Stimmen für die Einstellungen
#[tauri::command]
fn voice_status(state: State<'_, AppState>) -> serde_json::Value {
    let s = state.settings();
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "eleven": voice::eleven_usable(&s),
        "azure": voice::azure_on(&s),
        "frei": nova_core::freistimme::status(),
    })
}

/// ElevenLabs-Problem seit dem letzten Abholen (leer = alles gut)
#[tauri::command]
fn voice_problem() -> String {
    voice::take_problem()
}

#[tauri::command]
async fn list_voices(state: State<'_, AppState>) -> CmdResult<Vec<voice::Voice>> {
    voice::list_voices(&state.settings()).await.map_err(err)
}

#[tauri::command]
fn set_busy(state: State<'_, AppState>, busy: bool) {
    state.busy.store(busy, Ordering::Relaxed);
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> PublicSettings {
    state.settings().public()
}

#[tauri::command]
fn save_settings(app: tauri::AppHandle, state: State<'_, AppState>, settings: Settings) -> CmdResult<PublicSettings> {
    let merged = state.settings().merge_from_ui(settings);
    voice::reset_pause();
    merged.save(&state.settings_path).map_err(err)?;
    let moved = state.settings().home_place != merged.home_place || state.settings().begleiter != merged.begleiter;
    *state.settings.write().unwrap_or_else(|e| e.into_inner()) = merged.clone();
    if moved {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || place_home(&a));
    }
    Ok(merged.public())
}

#[tauri::command]
fn list_events(state: State<'_, AppState>, days: i64) -> CmdResult<Vec<Occurrence>> {
    let now = Local::now().naive_local();
    let start = now.date().and_hms_opt(0, 0, 0).unwrap_or(now);
    state.calendar.occurrences(start, start + Duration::days(days.clamp(1, 400))).map_err(err)
}

#[tauri::command]
fn add_event(
    state: State<'_, AppState>,
    title: String,
    start: String,
    kind: String,
    recurrence: String,
    remind_minutes_before: Option<i64>,
) -> CmdResult<i64> {
    state
        .calendar
        .add(NewEvent {
            title,
            start,
            kind: Some(kind),
            recurrence: Some(recurrence).filter(|r| !r.is_empty()),
            remind_minutes_before,
            notes: None,
        })
        .map_err(err)
}

#[tauri::command]
fn delete_event(state: State<'_, AppState>, id: i64) -> CmdResult<bool> {
    state.calendar.delete(id).map_err(err)
}

#[tauri::command]
fn list_facts(state: State<'_, AppState>) -> CmdResult<Vec<Fact>> {
    state.memory.facts().map_err(err)
}

#[tauri::command]
fn forget_fact(state: State<'_, AppState>, id: i64) -> CmdResult<bool> {
    state.memory.forget(id).map_err(err)
}

/// Live-Kurse für den Börsenticker in der Oberfläche (kostenlose Quellen, strukturiert).
#[tauri::command]
async fn markt_kurse(symbole: Option<String>) -> CmdResult<Vec<nova_core::tools::nachrichten::Kurs>> {
    let p = nova_core::tools::nachrichten::NachrichtenPlugin::new();
    Ok(p.quotes(symbole.as_deref().unwrap_or("")).await)
}

/// Echter Tagesverlauf (Intraday) eines Wertes für das große Chart im Cockpit.
#[tauri::command]
async fn markt_verlauf(symbol: String) -> CmdResult<nova_core::tools::nachrichten::Verlauf> {
    let p = nova_core::tools::nachrichten::NachrichtenPlugin::new();
    Ok(p.verlauf(&symbol).await)
}

/// Schlagzeilen mit grober Verortung für den Globus (Welt-Netz).
#[tauri::command]
async fn welt_news(thema: Option<String>) -> CmdResult<Vec<nova_core::tools::nachrichten::NewsPunkt>> {
    let p = nova_core::tools::nachrichten::NachrichtenPlugin::new();
    Ok(p.news_punkte(thema.as_deref().unwrap_or("")).await)
}

/// Mehrere Tagesverläufe fürs Markt-Raster (6+ Charts) im Cockpit.
#[tauri::command]
async fn markt_raster(symbole: Option<String>) -> CmdResult<Vec<nova_core::tools::nachrichten::Verlauf>> {
    let p = nova_core::tools::nachrichten::NachrichtenPlugin::new();
    Ok(p.verlauf_viele(symbole.as_deref().unwrap_or("")).await)
}

/// Wettervorschau fürs Cockpit: ohne Ort Südtirol, sonst jeder Ort der Welt.
#[tauri::command]
async fn wetter(ort: Option<String>) -> CmdResult<nova_core::tools::nachrichten::Wetter> {
    match ort.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
        Some(o) => nova_core::welt::wetter_ort(o).await,
        None => Ok(nova_core::tools::nachrichten::NachrichtenPlugin::new().wetter().await),
    }
}

/// Öffnet einen Link von einer Whiteboard-Karte im Standardbrowser (nur https).
#[tauri::command]
fn open_url(url: String) -> CmdResult<()> {
    if !url.to_lowercase().starts_with("https://") {
        return Err("Nur https-Links".into());
    }
    open::that_detached(url).map_err(err)
}

/// Esc-Taste oder Stopp-Knopf: Nova hört sofort mit dem aktuellen Vorhaben auf.
#[tauri::command]
fn stop_nova(state: State<'_, AppState>) {
    state.brain.stop();
}

/// Der Nutzer klickt „Freigeben“ / „Übernehmen“ auf dem Whiteboard. Claude selbst kann das nicht auslösen.
#[tauri::command]
fn approve_change(app: tauri::AppHandle, state: State<'_, AppState>, kind: String, name: String) -> CmdResult<()> {
    if state.control_active.load(Ordering::SeqCst) {
        return Err("Nicht, während Nova den PC steuert.".into());
    }
    match kind.as_str() {
        "faehigkeit" => skills::approve(&state.data_dir.join("faehigkeiten"), &name).map_err(err),
        "oberflaeche" => {
            selfedit::approve(&state.data_dir.join("oberflaeche")).map_err(err)?;
            let _ = app.emit("nova-reload", ());
            Ok(())
        }
        _ => Err("Unbekannt".into()),
    }
}

#[tauri::command]
fn reject_change(state: State<'_, AppState>, kind: String, name: String) -> CmdResult<()> {
    match kind.as_str() {
        "faehigkeit" => skills::reject(&state.data_dir.join("faehigkeiten"), &name).map_err(err),
        "oberflaeche" => selfedit::reject(&state.data_dir.join("oberflaeche")).map_err(err),
        _ => Err("Unbekannt".into()),
    }
}

/// Oberfläche komplett aufs Original zurücksetzen (Notausgang in den Einstellungen).
#[tauri::command]
fn reset_ui(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    selfedit::reset(&state.data_dir.join("oberflaeche"), false).map_err(err)?;
    reload_ui(app);
    Ok(())
}

/// Lädt die (evtl. von Nova veränderte) Oberfläche neu.
#[tauri::command]
fn reload_ui(app: tauri::AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.navigate(ui_url());
        watch_ui(app.clone());
    }
}

/// Die Oberfläche meldet sich. Gibt einen Hinweis zurück, falls sie vorher kaputt war.
#[tauri::command]
fn ui_ready(state: State<'_, AppState>) -> Option<String> {
    log::info!("Oberfläche hat sich gemeldet");
    state.ui_ready.store(true, Ordering::SeqCst);
    state
        .ui_fallback
        .swap(false, Ordering::SeqCst)
        .then(|| "Meine geänderte Oberfläche hat nicht geladen, deshalb siehst du gerade das Original. Sag mir, was ich reparieren soll, oder setz sie in den Einstellungen zurück.".into())
}

/// Meldet sich die Oberfläche nicht innerhalb von 12 Sekunden, laden wir das eingebaute Original.
fn watch_ui(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    state.ui_ready.store(false, Ordering::SeqCst);
    let ready = state.ui_ready.clone();
    let fallback = state.ui_fallback.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(12)).await;
        if !ready.load(Ordering::SeqCst) {
            log::warn!("Oberfläche hat sich nicht gemeldet, lade das Original");
            fallback.store(true, Ordering::SeqCst);
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.navigate(bundled_ui_url());
            }
        }
    });
}

#[tauri::command]
fn get_focus(state: State<'_, AppState>) -> Option<String> {
    state.memory.get_profile("aktueller_fokus")
}

/// Hintergrund: alle 20 Sekunden Erinnerungen prüfen und ggf. selbst nachdenken.
fn start_scheduler(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut scheduler = Scheduler::new(Local::now().naive_local());
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            let state = app.state::<AppState>();
            let settings = state.settings();
            let busy = state.busy.load(Ordering::Relaxed);
            // Nach 10 Minuten Pause: Gelerntes sichern, dann frisches Gespräch
            state.brain.consolidate_if_idle(std::time::Duration::from_secs(10 * 60)).await;
            // Abgeschlossene Gespräche (PC und Handy) zusammenfassen und durchsuchbar ablegen
            state.brain.build_episodes().await;
            let result = scheduler.tick(Local::now().naive_local(), &settings, &state.memory, &state.calendar, busy);
            // Lebt Nova auf dem Handy, kommen Erinnerungen und Gedanken dort als Nachricht an.
            let on_handy = state.handy.device() == Device::Handy;
            for notice in result.notices {
                if on_handy {
                    let _ = state.handy.send(&notice.text).await;
                } else {
                    let _ = app.emit("nova-notice", notice);
                }
            }
            if result.think && (settings.freellm_on() || settings.paid_api()) {
                if let Some(text) = state.brain.proactive_thought().await {
                    if on_handy {
                        let _ = state.handy.send(&text).await;
                    } else {
                        let _ = app.emit("nova-notice", Notice { kind: "gedanke".into(), text });
                    }
                }
            }
        }
    });
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    tauri::Builder::default()
        // Nova gibt es nur einmal: Ein zweiter Start (Autostart + Doppelklick) zeigt nur das laufende Fenster
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
            }
        }))
        .register_uri_scheme_protocol("nova", |ctx, request| {
            let app = ctx.app_handle();
            let file = request.uri().path().trim_start_matches('/');
            let file = if file.is_empty() { "index.html" } else { file };
            let ui_dir = app.path().app_data_dir().map(|d| d.join("oberflaeche")).unwrap_or_default();
            let resolver = app.asset_resolver();
            let bundled = |f: &str| resolver.get(f.to_string()).map(|a| a.bytes);
            let builder = tauri::http::Response::builder();
            let inhalt = if ist_beigabe(file) {
                bundled(file)
            } else {
                selfedit::serve_live(&ui_dir, &app.package_info().version.to_string(), &bundled, file)
            };
            match inhalt {
                Some(bytes) => {
                    // Große, unveränderliche Beigaben darf der Browser behalten; die Oberfläche selbst nie (Updates!)
                    let cache = if ist_beigabe(file) { "max-age=86400" } else { "no-store" };
                    builder
                        .header("Content-Type", mime_von(file))
                        .header("Content-Security-Policy", CSP)
                        .header("Cache-Control", cache)
                        .body(bytes)
                }
                None => builder.status(404).body(Vec::new()),
            }
            .unwrap_or_default()
        })
        .setup(|app| {
            // Ältere Nova-Versionen (ohne diese Sperre) laufen evtl. noch daneben: beenden, sonst reden zwei Novas
            pcsetup::end_other_instances();
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            // Die Wache zuerst: Sie läuft immer und lässt sich nicht abschalten. Zweiter Anker in einem anderen
            // Ordner (Local statt Roaming), damit ein gelöschtes Protokoll auffällt.
            let wache = nova_core::wache::wache();
            let anchor2 = app.path().app_local_data_dir().ok().map(|d| d.join("wache-anker.json"));
            wache.init(&data_dir.join("wache"), anchor2.as_deref());
            let alarm_app = app.handle().clone();
            wache.set_alarm(Arc::new(move |text: &str| {
                let _ = alarm_app.emit("nova-notice", Notice { kind: "sicherheit".into(), text: text.to_string() });
                // Auch aufs Handy (über WLAN oder die Fernverbindung)
                let (app, text) = (alarm_app.clone(), text.to_string());
                tauri::async_runtime::spawn(async move {
                    if let Some(state) = app.try_state::<AppState>() {
                        state.link.push_notice(&text);
                    }
                });
            }));
            wache.start_watch();
            // Kostenlose Stimme und Spracherkennung als Ersatz für ElevenLabs bereitlegen (einmalig im Hintergrund)
            nova_core::freistimme::set_dir(&data_dir);
            nova_core::nutzung::set_dir(&data_dir);
            nova_core::freistimme::ensure_installed();
            let settings_path = data_dir.join("settings.json");
            let settings = Arc::new(RwLock::new(Settings::load(&settings_path)));
            let db = Db::open(&data_dir.join("nova.db"))?;
            let memory = Memory::new(db.clone());
            let calendar = Calendar::new(db);

            let mut registry = Registry::new();
            registry.register(Arc::new(MemoryPlugin { memory: memory.clone() }))?;
            registry.register(Arc::new(CalendarPlugin { calendar: calendar.clone() }))?;
            registry.register(Arc::new(ListsPlugin { memory: memory.clone() }))?;
            registry.register(Arc::new(nova_core::tools::auftraege::AuftraegePlugin { memory: memory.clone() }))?;
            registry.register(Arc::new(schnell::SchnellPlugin { settings: settings.clone() }))?;
            schnell::vorwaermen();
            // Programme im Hintergrund lesen und bedienen (Bedienbaum statt Maus) + Spotify in einem Schritt
            registry.register(schnell::desktop_plugin(&data_dir))?;
            registry.register(Arc::new(nova_core::tools::ki::KiPlugin::new(settings.clone())))?;
            registry.register(Arc::new(nova_core::tools::internet::InternetPlugin::new(Arc::new(skills::PowerShell))))?;
            registry.register(Arc::new(nova_core::tools::anleitungen::AnleitungenPlugin::new(
                data_dir.join("anleitungen"),
                Arc::new(skills::PowerShell),
            )))?;
            registry.register(Arc::new(nova_core::tools::beobachter::BeobachterPlugin { memory: memory.clone() }))?;
            registry.register(Arc::new(nova_core::tools::virenscan::VirenscanPlugin))?;
            registry.register(Arc::new(nova_core::tools::nachrichten::NachrichtenPlugin::new()))?;
            let enroll_handle = app.handle().clone();
            let voices = Arc::new(voiceprint::Voices::new(memory.clone()));
            registry.register(Arc::new(voiceprint::StimmePlugin {
                voices: voices.clone(),
                memory: memory.clone(),
                settings: settings.clone(),
                settings_path: settings_path.clone(),
                start_enroll: Arc::new(move || {
                    let _ = enroll_handle.emit("nova-enroll", ());
                }),
            }))?;
            registry.register(Arc::new(nova_core::tools::video::VideoPlugin::new(
                settings.clone(),
                settings_path.clone(),
                Arc::new(skills::PowerShell),
            )))?;
            registry.register(Arc::new(PcPlugin { settings: settings.clone(), system: Arc::new(RealSystem) }))?;
            registry.register(Arc::new(nova_core::tools::citrus::CitrusPlugin { system: Arc::new(nova_core::tools::pc::RealSystem) }))?;
            // Nachprüfen: Nova sieht nach jeder Aktion selbst nach, ob sie wirklich gewirkt hat
            nachpruefung::starten(app.handle());
            let handle = app.handle().clone();
            let emit: Emit = Arc::new(move |event: BoardEvent| {
                let _ = handle.emit("nova-board", event);
            });
            registry.register(Arc::new(DisplayPlugin { emit: emit.clone() }))?;
            registry.register(Arc::new(DiscordPlugin { settings: settings.clone(), api: Arc::new(HttpDiscord::default()) }))?;
            // Selbsterweiterung: eigene Fähigkeiten (Skripte) und eigenes Aussehen/Verhalten
            registry.register(Arc::new(SkillsPlugin {
                dir: data_dir.join("faehigkeiten"),
                runner: Arc::new(skills::PowerShell),
                emit: emit.clone(),
                settings: settings.clone(),
                melde: Arc::new(|text| schnell::protokoll("info", text)),
            }))?;
            // Notizbuch wie Obsidian (+ SEELE.md) und optional OpenClaw als zweite Hände
            registry.register(Arc::new(nova_core::tools::notizbuch::NotizbuchPlugin {
                settings: settings.clone(),
                standard: herzschlag::standard_ordner(&data_dir),
            }))?;
            registry.register(Arc::new(nova_core::tools::openclaw::OpenClawPlugin { settings: settings.clone() }))?;
            let resolver_handle = app.handle().clone();
            let reload_handle = app.handle().clone();
            registry.register(Arc::new(SelfEditPlugin {
                ui_dir: data_dir.join("oberflaeche"),
                bundled_files: UI_FILES.iter().map(|s| s.to_string()).collect(),
                bundled: Arc::new(move |f| resolver_handle.asset_resolver().get(f.to_string()).map(|a| a.bytes)),
                emit,
                reload: Arc::new(move || {
                    let _ = reload_handle.emit("nova-reload", ());
                }),
                memory: memory.clone(),
                settings: settings.clone(),
                settings_path: settings_path.clone(),
                version: app.package_info().version.to_string(),
            }))?;

            // PC-Ton mithören (Discord-Call, Videos): Gehörtes geht an Nova, der antwortet, wenn es passt.
            let busy = Arc::new(AtomicBool::new(false));
            let heard_handle = app.handle().clone();
            registry.register(Arc::new(nova_core::hearing::HearingPlugin {
                capture: Arc::new(audio::Loopback),
                settings: settings.clone(),
                busy: busy.clone(),
                active: Arc::new(AtomicBool::new(false)),
                on_heard: Arc::new(move |text: String| {
                    let app = heard_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app.state::<AppState>();
                        if state.busy.load(Ordering::SeqCst) || state.handy.device() == Device::Handy {
                            return;
                        }
                        if let Some(reply) = state.brain.overheard(&text).await {
                            let _ = app.emit("nova-say", serde_json::json!({"heard": text, "reply": reply}));
                        }
                    });
                }),
            }))?;

            // Handy-Modus: Nova lebt entweder am PC oder auf dem Handy (Discord-Chat)
            let link = Arc::new(Link::new(settings.clone(), settings_path.clone(), memory.clone()));
            let handy = Arc::new(
                Handy::new(settings.clone(), memory.clone(), Arc::new(HttpDiscord::default())).with_link(link.clone()),
            );
            let switch_handle = app.handle().clone();
            registry.register(Arc::new(HandyPlugin {
                handy: handy.clone(),
                on_switch: Arc::new(move |d| {
                    let _ = switch_handle.emit("nova-location", if d == Device::Handy { "handy" } else { "pc" });
                    let app = switch_handle.clone();
                    let _ = switch_handle.run_on_main_thread(move || place_home(&app));
                }),
            }))?;

            // Handy-Steuerung: Handy-Nachrichten ansagen, Aufträge ans Handy geben
            registry.register(Arc::new(nova_core::handyfern::HandyfernPlugin { link: link.clone() }))?;

            // Bildschirme und offene Fenster; der gewählte Bildschirm gilt auch für die Bildschirmsteuerung
            let monitor = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            registry.register(Arc::new(desktop::DesktopPlugin { monitor: monitor.clone() }))?;
            // Im Hintergrund steuern, ohne ihm beim Zocken die Maus wegzunehmen
            registry.register(Arc::new(hintergrund::HintergrundPlugin))?;
            registry.register(Arc::new(nova_core::wache::SicherheitPlugin))?;
            registry.register(Arc::new(nova_core::tools::email::EmailPlugin { settings: settings.clone() }))?;
            // Stream-Assistent: OBS, VTube Studio, Stream-Titel (ohne Maus)
            registry.register(Arc::new(nova_core::tools::obs::ObsPlugin::new(
                settings.clone(),
                settings_path.clone(),
                Arc::new(desktop::WinFenster),
            )))?;
            // Dateien: ansehen, finden, in den Papierkorb (nie endgültig)
            registry.register(Arc::new(nova_core::tools::dateien::DateienPlugin { papierkorb: Arc::new(laufwerk::in_den_papierkorb) }))?;
            // Welt: Wege, Wetter überall, Flugzeuge, Raketen und der Blick auf den Bildschirm
            registry.register(Arc::new(nova_core::tools::welt::WeltPlugin { settings: settings.clone(), bildschirm: Arc::new(computer::bildschirme_fuer_ki) }))?;
            // Finanzen: Nova liest und schreibt denselben Speicher wie das Cockpit-Fenster
            registry.register(Arc::new(nova_core::tools::finanzen::FinanzenPlugin {
                dir: data_dir.clone(),
                geaendert: {
                    let h = app.handle().clone();
                    Arc::new(move || {
                        let _ = h.emit("cockpit-geaendert", ());
                    })
                },
            }))?;
            // Twitch: Chat mitlesen, Chat-Wache (Spoiler, !nova), löschen/pinnen/Timeout, Clips
            let twitch = nova_core::tools::twitch::TwitchPlugin::new(settings.clone(), settings_path.clone(), {
                let h = app.handle().clone();
                Arc::new(move |e| match e {
                    nova_core::tools::twitch::Ereignis::Protokoll(art, text) => schnell::protokoll(art, &text),
                    nova_core::tools::twitch::Ereignis::Ansage(text) => {
                        let _ = h.emit("nova-notice", Notice { kind: "chat".into(), text });
                    }
                })
            });
            registry.register(Arc::new(nova_core::tools::twitch::TwitchWerkzeuge(twitch.clone())))?;
            tauri::async_runtime::spawn(async move { twitch.starten() });

            // Claude über sein Abo (Claude Code am PC) statt über die bezahlte API
            let abo = Arc::new(nova_core::abo::ClaudeCli::new(data_dir.clone()));
            let brain = Brain::new(settings.clone(), memory.clone(), registry, Arc::new(HttpTransport::default()))
                .with_free(Arc::new(nova_core::brain::FreeTransport::new(settings.clone())))
                .with_abo(abo.clone())
                // ChatGPT über sein ChatGPT-Abo (Codex am PC), teilt sich Novas Werkzeug-Dienst
                .with_chatgpt(Arc::new(nova_core::abo::CodexCli::new(data_dir.clone(), abo.shared_mcp())))
                // Satz-für-Satz-Sprechen: jeder fertige Satz geht sofort an die Oberfläche (schnelle Antworten)
                .with_say({
                    let h = app.handle().clone();
                    Arc::new(move |satz: &str| {
                        let _ = h.emit("nova-sprich", satz.to_string());
                    })
                });
            let control_active = Arc::new(AtomicBool::new(false));
            let stop = brain.stop_flag();
            // Die schnelle Hand teilt Stopp-Flagge und „steuert gerade“ mit dem Gehirn, hat aber ihren eigenen Bildschirm
            let hand = hand::Hand::new(Arc::new(computer::Control {
                app: app.handle().clone(),
                stop: stop.clone(),
                active: control_active.clone(),
                own_escape: Arc::new(AtomicBool::new(false)),
                monitor: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
                previous: Default::default(),
                hid_nova: Default::default(),
                spiel_egal: true,
                tempo: std::sync::atomic::AtomicU8::new(3),
                ausschnitt: Default::default(),
            }));
            let brain = Arc::new(brain.with_computer(Arc::new(computer::Control {
                app: app.handle().clone(),
                stop,
                active: control_active.clone(),
                own_escape: Arc::new(AtomicBool::new(false)),
                monitor,
                previous: Default::default(),
                hid_nova: Default::default(),
                spiel_egal: false,
                tempo: Default::default(),
                ausschnitt: Default::default(),
            })));
            {
                // Novas Werkzeuge für Claude Code (nur 127.0.0.1, mit Zufallsschlüssel)
                let b: Arc<dyn nova_core::abo::McpHandler> = brain.clone();
                tauri::async_runtime::spawn(async move {
                    match nova_core::abo::serve(b).await {
                        Ok(z) => abo.set_mcp(z),
                        Err(e) => log::warn!("Werkzeug-Dienst für Claude Code startet nicht: {e}"),
                    }
                });
            }
            app.manage(AppState {
                settings,
                settings_path,
                memory,
                calendar,
                brain,
                busy,
                data_dir: data_dir.clone(),
                control_active,
                ui_ready: Arc::new(AtomicBool::new(false)),
                ui_fallback: Arc::new(AtomicBool::new(false)),
                handy,
                link: link.clone(),
                voices,
                hand,
            });
            // Kleiner Server im Heimnetz für die Nova-App (Port 7341) und Fernverbindung übers Internet
            let phone_host: Arc<dyn LinkHost> = Arc::new(PhoneHost { app: app.handle().clone() });
            let relay_url = link.settings.read().map(|s| s.relay_url.clone()).unwrap_or_default();
            if !relay_url.trim().is_empty() {
                let relay = nova_core::relay::Relay::new(&relay_url, link.clone());
                let _ = link.relay.set(relay.clone());
                let host = phone_host.clone();
                let (relay_b, host_b) = (relay.clone(), phone_host.clone());
                tauri::async_runtime::spawn(async move { relay.run(host).await });
                // Brillen-Web-App (Meta Ray-Ban Display) fragt über ihren eigenen Briefkasten
                tauri::async_runtime::spawn(async move { relay_b.run_brille(host_b).await });
            }
            tauri::async_runtime::spawn(async move {
                if let Err(e) = link::serve(link, phone_host).await {
                    log::warn!("Handy-Verbindung nicht gestartet: {e}");
                }
            });

            let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::CustomProtocol(ui_url()))
                .title("Nova")
                .inner_size(1180.0, 760.0)
                .min_inner_size(820.0, 560.0)
                .visible(false)
                // durchsichtig, damit der Begleiter (runder Kopf) ohne Kasten auf dem Desktop sitzt;
                // im großen Fenster malt die Oberfläche ihren dunklen Hintergrund selbst
                .transparent(true)
                .background_color(tauri::window::Color(0, 0, 0, 0))
                .on_permission_request(|_, art| mikro::anfrage(art))
                .build()?;
            // Novas Ohr braucht das Mikrofon: Freigabe für die eigene Oberfläche selbst setzen (keine Rückfrage, die untergeht)
            mikro::freigeben(&main);
            // Schließen = Nova läuft unsichtbar weiter (damit das Handy ihn erreicht). Richtig beenden: Tray-Symbol.
            let close_handle = app.handle().clone();
            main.on_window_event(move |event| {
                if let tauri::WindowEvent::Moved(pos) = event {
                    begleiter::verschoben(&close_handle, *pos);
                }
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let app = close_handle.clone();
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.hide();
                    }
                    tauri::async_runtime::spawn(async move {
                        // Gelerntes trotzdem sichern
                        let brain = app.state::<AppState>().brain.clone();
                        let _ = tokio::time::timeout(std::time::Duration::from_secs(25), brain.consolidate()).await;
                    });
                }
            });
            build_tray(app.handle())?;
            pcsetup::ensure_autostart();
            if !pcsetup::setup_done(&data_dir) {
                if let Err(e) = pcsetup::run_setup(&data_dir) {
                    log::warn!("PC-Einrichtung: {e}");
                }
            }
            place_home(app.handle());
            begleiter::merken_schleife(app.handle().clone());
            watch_ui(app.handle().clone());
            // Kleine Leiste, solange Nova den PC steuert. Für Screenshots unsichtbar (content_protected).
            WebviewWindowBuilder::new(app, "control", WebviewUrl::App("control.html".into()))
                .title("Nova steuert")
                .inner_size(420.0, 44.0)
                .decorations(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .visible(false)
                .content_protected(true)
                .background_color(tauri::window::Color(14, 17, 23, 255))
                .build()?;

            // Durchsichtiges Fenster, auf dem Nova eine Stelle markiert („hier klicken“). Lässt Klicks durch, für
            // Bildschirmfotos unsichtbar. Fehlt es (alte Windows-Version), geht alles andere trotzdem.
            if let Err(e) = WebviewWindowBuilder::new(app, "zeiger", WebviewUrl::App("zeiger.html".into()))
                .title("Nova zeigt")
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false)
                .visible(false)
                .content_protected(true)
                .build()
            {
                log::warn!("Zeige-Fenster nicht verfügbar: {e}");
            }

            start_scheduler(app.handle().clone());
            leerlauf::starte(app.handle().clone());
            herzschlag::starte(app.handle().clone());
            schnell::protokoll("info", &stand::start_zeile(&app.state::<AppState>().settings(), &app.package_info().version.to_string()));
            start_handy_loop(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            nachpruefung::karte_quittung,
            begleiter::begleiter_modus,
            begleiter::begleiter_ziehen,
            begleiter::begleiter_schalten,
            hand::hand,
            hand::hand_neu,
            hand::hand_blick,
            hand::weg_merken,
            hand::wege_text,
            hand::wege_anzahl,
            hand::wege_vergessen,
            hand::fenster_setzen,
            claude_status,
            claude_einrichten,
            chatgpt_status,
            chatgpt_einrichten,
            security_status,
            security_unlock,
            security_lock,
            ask,
            greet,
            new_conversation,
            speak,
            transcribe,
            check_wake,
            list_voices,
            set_busy,
            get_settings,
            save_settings,
            list_events,
            add_event,
            delete_event,
            list_facts,
            forget_fact,
            markt_kurse,
            markt_verlauf,
            markt_raster,
            wetter,
            welt_news,
            get_focus,
            open_url,
            schnell::programm_oeffnen,
            schnell::medientaste,
            schnell::log_ereignis,
            schnell::ki_protokoll,
            schnell::schnellbefehl,
            schnell::musik_direkt,
            schnell::musik_laeuft,
            finanz::cockpit_lesen,
            finanz::cockpit_schreiben,
            finanz::cockpit_auswertung,
            finanz::finanzen_ansicht,
            finanz::cockpit_uebernehmen,
            finanz::cockpit_bild,
            finanz::cockpit_ki,
            finanz::cockpit_oeffnen,
            finanz::finanz_hinweise,
            finanz::bruecke_einrichten,
            finanz::brille_zugang,
            finanz::brille_web_link,
            notizbuch_oeffnen,
            finanz::freellm_starten,
            stream::twitch_verbinden,
            stream::twitch_pruefen,
            stream::clip,
            welt::ort_finden,
            welt::wetter_karte,
            welt::route,
            welt::flugzeuge,
            welt::flug_track,
            welt::satelliten,
            welt::raketen,
            welt::schiffe,
            laufwerk::laufwerke,
            laufwerk::laufwerk_inhalt,
            laufwerk::ordner_groessen,
            laufwerk::in_papierkorb,
            stand::brain_overview,
            stand::ki_nutzung,
            stand::stimmen_stand,
            live_werkzeuge,
            werkzeug_direkt,
            stand::echtzeit_zugang,
            stand::echtzeit_merken,
            stand::karten_zugang,
            stand::feedback,
            stand::person_vergessen,
            stand::selbsttest,
            stop_nova,
            approve_change,
            reject_change,
            reset_ui,
            reload_ui,
            ui_ready,
            get_location,
            hear,
            voice_problem,
            check_voice_key,
            voice_status,
            voice_check,
            tonfall,
            ask_guest,
            voice_features,
            voice_enroll,
            voice_enrolled,
            toggle_corner,
            pair_phone,
            pair_answer,
            autologon_setup,
            switch_target,
            pc_setup,
        ])
        .run(tauri::generate_context!())
        .expect("Nova konnte nicht starten");
}
