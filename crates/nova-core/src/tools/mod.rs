//! Werkzeuge (Tools), die Claude benutzen darf. Jede Fähigkeit ist ein Plugin.
//!
//! Neues Plugin (z.B. Garmin, Discord, Videoschnitt):
//! 1. Struct anlegen und `Plugin` implementieren (`tools`, `handle`, optional `context`).
//! 2. In `src-tauri/src/main.rs` beim Start registrieren.
//!
//! Claude sieht das neue Werkzeug dann automatisch.

pub mod anleitungen;
pub mod auftraege;
pub mod beobachter;
pub mod calendar;
pub mod chatwache;
pub mod citrus;
pub mod dateien;
pub mod desktop;
pub mod discord;
pub mod email;
pub mod finanzen;
pub mod display;
pub mod internet;
pub mod ki;
pub mod lists;
pub mod memory;
pub mod nachrichten;
pub mod notizbuch;
pub mod obs;
pub mod openclaw;
pub mod pc;
pub mod selfedit;
pub mod twitch;
pub mod skills;
pub mod video;
pub mod virenscan;
pub mod welt;

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ToolError(pub String);

impl ToolError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl From<anyhow::Error> for ToolError {
    fn from(e: anyhow::Error) -> Self {
        Self(e.to_string())
    }
}

#[async_trait::async_trait]
pub trait Plugin: Send + Sync {
    fn name(&self) -> &str;
    fn tools(&self) -> Vec<Value>;
    fn handle(&self, tool: &str, args: &Value) -> Result<String, ToolError>;
    /// Für Plugins, die das Internet brauchen (z.B. Discord). Standard: ruft `handle` auf.
    async fn handle_async(&self, tool: &str, args: &Value) -> Result<String, ToolError> {
        self.handle(tool, args)
    }
    /// Kurzer Kontext, der bei jeder Anfrage mitgeschickt wird.
    fn context(&self) -> String {
        String::new()
    }
}

/// Baut eine Tool-Definition im Format der Claude API.
pub fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "input_schema": {"type": "object", "properties": properties, "required": required}
    })
}

pub fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn arg_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
    })
}

#[derive(Clone, Default)]
pub struct Registry {
    plugins: Vec<Arc<dyn Plugin>>,
    by_tool: HashMap<String, usize>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, plugin: Arc<dyn Plugin>) -> anyhow::Result<()> {
        let idx = self.plugins.len();
        for t in plugin.tools() {
            let name = t["name"].as_str().unwrap_or_default().to_string();
            anyhow::ensure!(
                !self.by_tool.contains_key(&name),
                "Tool '{name}' ist doppelt registriert"
            );
            self.by_tool.insert(name, idx);
        }
        self.plugins.push(plugin);
        Ok(())
    }

    /// Sortiert, damit die Liste stabil bleibt (wichtig für Prompt-Caching).
    pub fn definitions(&self) -> Vec<Value> {
        let mut defs: Vec<Value> = self.plugins.iter().flat_map(|p| p.tools()).collect();
        defs.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        defs
    }

    pub fn context(&self) -> String {
        self.plugins
            .iter()
            .map(|p| p.context())
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Führt ein Werkzeug aus: (Ergebnis, ist_fehler). Ein Absturz im Plugin reißt Nova nicht mit.
    pub async fn call(&self, tool: &str, args: &Value) -> (String, bool) {
        // Feste Werkzeuge stehen in der Tabelle; dynamische (z.B. selbst geschriebene Fähigkeiten) werden gesucht.
        let idx = self.by_tool.get(tool).copied().or_else(|| {
            self.plugins
                .iter()
                .position(|p| p.tools().iter().any(|t| t["name"] == tool))
        });
        let Some(idx) = idx else {
            return (format!("Unbekanntes Werkzeug: {tool}"), true);
        };
        let plugin = self.plugins[idx].clone();
        let (name, args) = (tool.to_string(), args.clone());
        match tokio::spawn(async move { plugin.handle_async(&name, &args).await }).await {
            Ok(Ok(out)) => (out, false),
            Ok(Err(e)) => (e.0, true),
            Err(_) => (format!("Interner Fehler in {tool}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Boom;
    impl Plugin for Boom {
        fn name(&self) -> &str {
            "boom"
        }
        fn tools(&self) -> Vec<Value> {
            vec![
                tool("boom", "kaputt", json!({}), &[]),
                tool("aaa", "ok", json!({}), &[]),
            ]
        }
        fn handle(&self, tool: &str, _: &Value) -> Result<String, ToolError> {
            match tool {
                "aaa" => Ok("ok".into()),
                _ => panic!("kaputt"),
            }
        }
    }

    #[tokio::test]
    async fn dispatch_errors_and_order() {
        let mut r = Registry::new();
        r.register(Arc::new(Boom)).unwrap();
        assert!(r.register(Arc::new(Boom)).is_err());
        assert_eq!(r.call("aaa", &json!({})).await, ("ok".into(), false));
        assert!(r.call("boom", &json!({})).await.1);
        assert_eq!(
            r.call("nix", &json!({})).await,
            ("Unbekanntes Werkzeug: nix".into(), true)
        );
        let names: Vec<_> = r
            .definitions()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, vec!["aaa", "boom"]);
    }
}
