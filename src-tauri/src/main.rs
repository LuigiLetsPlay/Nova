// Unter Windows kein zusätzliches Konsolenfenster im Release-Build
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use base64::Engine;
use chrono::{Duration, Local};
use nova_core::brain::{HttpTransport, GREETING};
use nova_core::calendar::{Calendar, NewEvent, Occurrence};
use nova_core::db::Db;
use nova_core::memory::{Fact, Memory};
use nova_core::scheduler::{Notice, Scheduler};
use nova_core::settings::{PublicSettings, Settings};
use nova_core::tools::{
    calendar::CalendarPlugin, discord::DiscordPlugin, discord::HttpDiscord, display::DisplayPlugin, memory::MemoryPlugin, pc::PcPlugin, pc::RealSystem, Registry,
};
use nova_core::{voice, wakeword, Brain};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tauri::{Emitter, Manager, State};

struct AppState {
    settings: Arc<RwLock<Settings>>,
    settings_path: PathBuf,
    memory: Memory,
    calendar: Calendar,
    brain: Arc<Brain>,
    busy: Arc<AtomicBool>,
}

impl AppState {
    fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
async fn ask(state: State<'_, AppState>, text: String) -> CmdResult<String> {
    Ok(state.brain.ask(&text, true).await)
}

#[tauri::command]
async fn greet(state: State<'_, AppState>) -> CmdResult<String> {
    Ok(state.brain.ask(GREETING, false).await)
}

#[tauri::command]
async fn new_conversation(state: State<'_, AppState>) -> CmdResult<()> {
    state.brain.reset().await;
    Ok(())
}

/// Gibt MP3 als Base64 zurück. Fehler -> die Oberfläche nutzt die Windows-Stimme.
#[tauri::command]
async fn speak(state: State<'_, AppState>, text: String) -> CmdResult<String> {
    let audio = voice::speak(&state.settings(), &text).await.map_err(err)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(audio))
}

#[tauri::command]
async fn transcribe(state: State<'_, AppState>, audio_b64: String, mime: String) -> CmdResult<String> {
    let audio = base64::engine::general_purpose::STANDARD.decode(audio_b64).map_err(err)?;
    voice::transcribe(&state.settings(), audio, &mime).await.map_err(err)
}

#[tauri::command]
fn check_wake(state: State<'_, AppState>, text: String) -> Option<String> {
    wakeword::split_wake_word(&text, &state.settings().wake_word)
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
fn save_settings(state: State<'_, AppState>, settings: Settings) -> CmdResult<PublicSettings> {
    let merged = state.settings().merge_from_ui(settings);
    merged.save(&state.settings_path).map_err(err)?;
    *state.settings.write().unwrap_or_else(|e| e.into_inner()) = merged.clone();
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

/// Öffnet einen Link von einer Whiteboard-Karte im Standardbrowser (nur https).
#[tauri::command]
fn open_url(url: String) -> CmdResult<()> {
    if !url.to_lowercase().starts_with("https://") {
        return Err("Nur https-Links".into());
    }
    open::that_detached(url).map_err(err)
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
            let result = scheduler.tick(Local::now().naive_local(), &settings, &state.memory, &state.calendar, busy);
            for notice in result.notices {
                let _ = app.emit("nova-notice", notice);
            }
            if result.think && !settings.anthropic_api_key.is_empty() {
                if let Some(text) = state.brain.proactive_thought().await {
                    let _ = app.emit("nova-notice", Notice { kind: "gedanke".into(), text });
                }
            }
        }
    });
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let settings_path = data_dir.join("settings.json");
            let settings = Arc::new(RwLock::new(Settings::load(&settings_path)));
            let db = Db::open(&data_dir.join("nova.db"))?;
            let memory = Memory::new(db.clone());
            let calendar = Calendar::new(db);

            let mut registry = Registry::new();
            registry.register(Arc::new(MemoryPlugin { memory: memory.clone() }))?;
            registry.register(Arc::new(CalendarPlugin { calendar: calendar.clone() }))?;
            registry.register(Arc::new(PcPlugin { settings: settings.clone(), system: Arc::new(RealSystem) }))?;
            let handle = app.handle().clone();
            registry.register(Arc::new(DisplayPlugin {
                emit: Arc::new(move |event| {
                    let _ = handle.emit("nova-board", event);
                }),
            }))?;
            registry.register(Arc::new(DiscordPlugin { settings: settings.clone(), api: Arc::new(HttpDiscord::default()) }))?;
            // Hier kommen später weitere Plugins dazu (Garmin, Discord, Videoschnitt, ...)

            let brain = Arc::new(Brain::new(
                settings.clone(),
                memory.clone(),
                registry,
                Arc::new(HttpTransport::default()),
            ));
            app.manage(AppState {
                settings,
                settings_path,
                memory,
                calendar,
                brain,
                busy: Arc::new(AtomicBool::new(false)),
            });
            start_scheduler(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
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
            get_focus,
            open_url,
        ])
        .run(tauri::generate_context!())
        .expect("Nova konnte nicht starten");
}
