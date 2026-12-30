//! Claude über sein Abo (z. B. Claude Max) statt über die bezahlte API.
//!
//! Nova startet dafür die offizielle Claude-Code-App am PC (`claude -p`), die mit seinem Abo angemeldet ist.
//! Ein API-Schlüssel wird ihr nie mitgegeben (auch keiner aus der Umgebung), damit nichts über Guthaben läuft.
//! Novas eigene Werkzeuge bekommt Claude Code über einen kleinen MCP-Dienst, der nur auf diesem PC (127.0.0.1)
//! und nur mit einem Zufallsschlüssel erreichbar ist. Jeder Werkzeugaufruf läuft dort durch dieselbe Wache wie sonst.
//! Die eingebauten Werkzeuge von Claude Code (Befehle, Dateien schreiben, Internet) bleiben aus: alles, was etwas
//! verändert, geht über Novas Werkzeuge und damit über die Wache.

use async_trait::async_trait;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// So lange darf eine Aufgabe über das Abo höchstens dauern.
const MAX_ZEIT: Duration = Duration::from_secs(10 * 60);
const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum AboError {
    #[error("Claude Code ist am PC noch nicht installiert")]
    Fehlt,
    #[error("Claude Code ist nicht mit deinem Abo angemeldet")]
    Login,
    #[error("Dein Claude-Abo ist gerade im Limit")]
    Limit(String),
    #[error("abgebrochen")]
    Gestoppt,
    #[error("Claude Code hat nicht geklappt: {0}")]
    Sonst(String),
}

/// Führt eine Aufgabe mit Claude über das Abo aus. `owner` = er selbst spricht (dann darf Claude Code auch
/// Dateien lesen); sonst nur Novas Werkzeuge, die die Wache für Gäste freigibt.
#[async_trait]
pub trait AboRunner: Send + Sync {
    async fn run(&self, prompt: &str, owner: bool, stop: Arc<AtomicBool>) -> Result<String, AboError>;
}

/// Novas Werkzeuge für Claude Code (implementiert das Gehirn).
#[async_trait]
pub trait McpHandler: Send + Sync {
    /// Werkzeug-Definitionen im Anthropic-Format (name, description, input_schema)
    fn mcp_tools(&self) -> Vec<Value>;
    /// Führt ein Werkzeug aus: (MCP-Inhalt, ist_fehler)
    async fn mcp_call(&self, name: &str, args: &Value) -> (Vec<Value>, bool);
}

#[derive(Debug, Clone)]
pub struct McpZugang {
    pub port: u16,
    pub token: String,
}

/// Startet den MCP-Dienst auf 127.0.0.1 (zufälliger Port, zufälliger Schlüssel).
pub async fn serve(handler: Arc<dyn McpHandler>) -> std::io::Result<McpZugang> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let token = crate::link::random_token();
    let t = token.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            let (h, t) = (handler.clone(), t.clone());
            tokio::spawn(async move {
                let _ = connection(sock, h, &t).await;
            });
        }
    });
    Ok(McpZugang { port, token })
}

/// Welches Programm benutzt die Verbindung von `from_port` zu Novas `to_port`? (Windows: netstat + tasklist)
fn program_on_port(from_port: u16, to_port: u16) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("netstat").args(["-ano", "-p", "TCP"]).creation_flags(NO_WINDOW).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let pid = text.lines().find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 5 && f[1].ends_with(&format!(":{from_port}")) && f[2].ends_with(&format!(":{to_port}"))).then(|| f[4].to_string())
        })?;
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .creation_flags(NO_WINDOW)
            .output()
            .ok()?;
        let line = String::from_utf8_lossy(&out.stdout).lines().next()?.to_string();
        let name = line.split(',').next()?.trim_matches('"').to_string();
        Some(format!("{name} (Prozess {pid})"))
    }
    #[cfg(not(windows))]
    {
        let _ = (from_port, to_port);
        None
    }
}

async fn connection(mut sock: tokio::net::TcpStream, h: Arc<dyn McpHandler>, token: &str) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 16384];
    let (head_end, len) = loop {
        let n = tokio::time::timeout(Duration::from_secs(30), sock.read(&mut tmp))
            .await
            .map_err(|_| std::io::Error::other("Zeitüberschreitung"))??;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.len() > MAX_BODY {
            return Ok(());
        }
        if let Some(e) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..e]).to_string();
            let len = header(&head, "content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            if len > MAX_BODY {
                return Ok(());
            }
            break (e + 4, len);
        }
    };
    while buf.len() < head_end + len {
        let n = tokio::time::timeout(Duration::from_secs(30), sock.read(&mut tmp))
            .await
            .map_err(|_| std::io::Error::other("Zeitüberschreitung"))??;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let first = head.lines().next().unwrap_or("");
    let auth = header(&head, "authorization").unwrap_or_default();
    let (status, out) = if !crate::link::same(&auth, &format!("Bearer {token}")) {
        // Ein anderes Programm auf dem PC probiert Novas Werkzeug-Zugang ohne Schlüssel: melden, mit Programmname
        // (nachsehen, solange die Verbindung noch offen ist)
        let ports = sock.peer_addr().ok().zip(sock.local_addr().ok()).map(|(p, l)| (p.port(), l.port()));
        let who = match ports {
            Some((from, to)) => tokio::task::spawn_blocking(move || program_on_port(from, to)).await.ok().flatten(),
            None => None,
        };
        crate::wache::wache().melden(
            crate::wache::Stufe::Mittel,
            "fremdes_programm",
            &format!("Programm auf diesem PC: {}", who.as_deref().unwrap_or("unbekannt")),
            "Ein Programm hat versucht, Novas Werkzeuge ohne Erlaubnis zu benutzen (abgewiesen).",
        );
        (401, json!({"error": "nicht erlaubt"}).to_string())
    } else if !first.starts_with("POST /mcp") {
        (405, String::new())
    } else {
        respond(h.as_ref(), &buf[head_end..head_end + len]).await
    };
    let text = match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        405 => "Method Not Allowed",
        _ => "Bad Request",
    };
    let msg = format!(
        "HTTP/1.1 {status} {text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
        out.len()
    );
    sock.write_all(msg.as_bytes()).await?;
    sock.shutdown().await
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

/// Eine JSON-RPC-Nachricht von Claude Code beantworten: (HTTP-Status, Antwort).
pub async fn respond(h: &dyn McpHandler, body: &[u8]) -> (u16, String) {
    let Ok(req) = serde_json::from_slice::<Value>(body) else {
        return (400, rpc_error(Value::Null, -32700, "Kein JSON"));
    };
    let Some(id) = req.get("id").cloned() else {
        return (202, String::new()); // Benachrichtigung
    };
    let result = match req["method"].as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": req["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "nova", "version": env!("CARGO_PKG_VERSION")},
        }),
        "ping" => json!({}),
        "tools/list" => json!({
            "tools": h.mcp_tools().into_iter().map(|t| json!({
                "name": t["name"],
                "description": t["description"],
                "inputSchema": t.get("input_schema").cloned().unwrap_or_else(|| json!({"type": "object"})),
            })).collect::<Vec<_>>()
        }),
        "tools/call" => {
            let name = req["params"]["name"].as_str().unwrap_or("");
            let args = req["params"].get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
            let (content, is_error) = h.mcp_call(name, &args).await;
            json!({"content": content, "isError": is_error})
        }
        other => return (200, rpc_error(id, -32601, &format!("Unbekannt: {other}"))),
    };
    (200, json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
}

fn rpc_error(id: Value, code: i64, msg: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}}).to_string()
}

/// Werkzeug-Ergebnis (Text oder Anthropic-Inhaltsblöcke) -> MCP-Inhalt.
pub fn to_mcp_content(out: &Value) -> Vec<Value> {
    match out {
        Value::String(t) => vec![json!({"type": "text", "text": t})],
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| match b["type"].as_str() {
                Some("text") => Some(json!({"type": "text", "text": b["text"]})),
                Some("image") => Some(json!({
                    "type": "image",
                    "data": b["source"]["data"],
                    "mimeType": b["source"]["media_type"],
                })),
                _ => None,
            })
            .collect(),
        other => vec![json!({"type": "text", "text": other.to_string()})],
    }
}

/// Die echte Claude-Code-App am PC.
pub struct ClaudeCli {
    ordner: PathBuf,
    zugang: Arc<OnceLock<McpZugang>>,
}

impl ClaudeCli {
    /// `ordner` = Novas Datenordner (dort liegt die Verbindungsdatei für Novas Werkzeuge)
    pub fn new(ordner: PathBuf) -> Self {
        Self { ordner, zugang: Arc::new(OnceLock::new()) }
    }

    /// Derselbe Werkzeug-Dienst für Codex (ChatGPT-Abo).
    pub fn shared_mcp(&self) -> Arc<OnceLock<McpZugang>> {
        self.zugang.clone()
    }

    pub fn set_mcp(&self, z: McpZugang) {
        let _ = self.zugang.set(z);
    }

    fn home() -> Option<PathBuf> {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
    }

    /// Wo ist Claude Code installiert? (PATH, sonst die üblichen Orte des Installers bzw. von npm)
    pub fn find() -> Option<PathBuf> {
        let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        if let Some(h) = Self::home() {
            dirs.push(h.join(".local").join("bin"));
            dirs.push(h.join(".claude").join("local"));
        }
        if let Some(a) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(a).join("npm"));
        }
        dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
    }

    fn command(exe: &Path) -> tokio::process::Command {
        let is_cmd = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
        let mut c = if is_cmd {
            let mut c = tokio::process::Command::new("cmd");
            c.arg("/C").arg(exe);
            c
        } else {
            tokio::process::Command::new(exe)
        };
        #[cfg(windows)]
        c.creation_flags(0x0800_0000); // kein Konsolenfenster
        // Nie über einen API-Schlüssel abrechnen lassen: nur das angemeldete Abo zählt.
        for k in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_MODEL",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
        ] {
            c.env_remove(k);
        }
        c.kill_on_drop(true);
        c
    }

    /// "bereit", "anmelden" (installiert, aber wohl nicht angemeldet) oder "fehlt".
    pub async fn status() -> &'static str {
        let Some(exe) = Self::find() else { return "fehlt" };
        let mut c = Self::command(&exe);
        c.arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let ok = matches!(
            tokio::time::timeout(Duration::from_secs(20), c.status()).await,
            Ok(Ok(s)) if s.success()
        );
        if !ok {
            return "fehlt";
        }
        let angemeldet = Self::home().is_some_and(|h| h.join(".claude").join(".credentials.json").is_file())
            || std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN").is_some();
        if angemeldet { "bereit" } else { "anmelden" }
    }
}

#[async_trait]
impl AboRunner for ClaudeCli {
    async fn run(&self, prompt: &str, owner: bool, stop: Arc<AtomicBool>) -> Result<String, AboError> {
        let exe = Self::find().ok_or(AboError::Fehlt)?;
        let z = self.zugang.get().ok_or_else(|| AboError::Sonst("Novas Werkzeug-Dienst läuft nicht".into()))?;
        let work = self.ordner.join("claude-abo");
        let _ = tokio::fs::create_dir_all(&work).await;
        let cfg_path = work.join("nova-mcp.json");
        let cfg = json!({"mcpServers": {"nova": {
            "type": "http",
            "url": format!("http://127.0.0.1:{}/mcp", z.port),
            "headers": {"Authorization": format!("Bearer {}", z.token)},
        }}});
        tokio::fs::write(&cfg_path, cfg.to_string()).await.map_err(|e| AboError::Sonst(e.to_string()))?;

        let mut c = Self::command(&exe);
        c.current_dir(&work)
            .arg("-p")
            .args(["--output-format", "json", "--max-turns", "60", "--permission-mode", "default"])
            .arg("--mcp-config")
            .arg(&cfg_path)
            .arg("--strict-mcp-config")
            // Beide Schreibweisen: je nach Claude-Code-Version greift nur die eine (sonst „Freigabe nicht verfügbar“)
            .args(["--allowedTools", if owner { "mcp__nova,mcp__nova__*,Read,Glob,Grep" } else { "mcp__nova,mcp__nova__*" }])
            .args([
                "--disallowedTools",
                if owner {
                    "Bash,Edit,Write,MultiEdit,NotebookEdit,WebFetch,WebSearch,Task"
                } else {
                    "Bash,Edit,Write,MultiEdit,NotebookEdit,WebFetch,WebSearch,Task,Read,Glob,Grep"
                },
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let out = run_child(c, prompt, &stop).await?;
        parse_output(&String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr))
    }
}

/// Startet das Programm, gibt ihm den Auftrag über stdin und wartet (Stopp und Zeitlimit beachten).
async fn run_child(mut c: tokio::process::Command, prompt: &str, stop: &AtomicBool) -> Result<std::process::Output, AboError> {
    c.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = c.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AboError::Fehlt,
        _ => AboError::Sonst(e.to_string()),
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(prompt.as_bytes()).await.map_err(|e| AboError::Sonst(e.to_string()))?;
        drop(stdin);
    }
    let out = child.wait_with_output();
    tokio::pin!(out);
    let start = Instant::now();
    loop {
        tokio::select! {
            r = &mut out => return r.map_err(|e| AboError::Sonst(e.to_string())),
            _ = tokio::time::sleep(Duration::from_millis(300)) => {
                if stop.load(Ordering::SeqCst) {
                    return Err(AboError::Gestoppt);
                }
                if start.elapsed() > MAX_ZEIT {
                    return Err(AboError::Sonst("hat zu lange gebraucht".into()));
                }
            }
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Programm im PATH oder an den üblichen Installationsorten suchen.
fn find_exe(base: &str) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) { vec![format!("{base}.exe"), format!("{base}.cmd")] } else { vec![base.to_string()] };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(h) = home() {
        dirs.push(h.join(".local").join("bin"));
        dirs.push(h.join(".claude").join("local"));
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(a).join("npm"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(l).join("Microsoft").join("WinGet").join("Links"));
    }
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// Befehl ohne Konsolenfenster; die genannten Umgebungsvariablen (API-Schlüssel) werden entfernt.
fn command(exe: &Path, remove_env: &[&str]) -> tokio::process::Command {
    let is_cmd = exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut c = if is_cmd {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").arg(exe);
        c
    } else {
        tokio::process::Command::new(exe)
    };
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // kein Konsolenfenster
    for k in remove_env {
        c.env_remove(k);
    }
    c.kill_on_drop(true);
    c
}

/// ChatGPT über sein ChatGPT-Abo: die offizielle Codex-App von OpenAI (`codex exec`), angemeldet mit seinem
/// ChatGPT-Konto. Ein OpenAI-API-Schlüssel wird ihr nie mitgegeben. Befehle laufen nur lesend (Sandbox), alles
/// Verändernde geht über Novas Werkzeuge und damit über die Wache.
pub struct CodexCli {
    ordner: PathBuf,
    zugang: Arc<OnceLock<McpZugang>>,
}

const OPENAI_ENV: [&str; 5] = ["OPENAI_API_KEY", "OPENAI_BASE_URL", "CODEX_API_KEY", "OPENAI_ORG_ID", "OPENAI_PROJECT"];

impl CodexCli {
    /// Teilt sich den Werkzeug-Dienst mit Claude Code (`ClaudeCli::shared_mcp`).
    pub fn new(ordner: PathBuf, zugang: Arc<OnceLock<McpZugang>>) -> Self {
        Self { ordner, zugang }
    }

    pub fn find() -> Option<PathBuf> {
        find_exe("codex")
    }

    /// "bereit", "anmelden" oder "fehlt".
    pub async fn status() -> &'static str {
        let Some(exe) = Self::find() else { return "fehlt" };
        let mut c = command(&exe, &OPENAI_ENV);
        c.args(["login", "status"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match tokio::time::timeout(Duration::from_secs(20), c.status()).await {
            Ok(Ok(st)) if st.success() => "bereit",
            Ok(Ok(_)) => "anmelden",
            _ => "fehlt",
        }
    }
}

#[async_trait]
impl AboRunner for CodexCli {
    async fn run(&self, prompt: &str, owner: bool, stop: Arc<AtomicBool>) -> Result<String, AboError> {
        if !owner {
            return Err(AboError::Sonst("nur für ihn selbst".into()));
        }
        let exe = Self::find().ok_or(AboError::Fehlt)?;
        // Nicht angemeldet: sofort weiter (sonst wartet Codex lange auf eine Verbindung)
        match Self::status().await {
            "fehlt" => return Err(AboError::Fehlt),
            "anmelden" => return Err(AboError::Login),
            _ => {}
        }
        let z = self.zugang.get().ok_or_else(|| AboError::Sonst("Novas Werkzeug-Dienst läuft nicht".into()))?;
        let work = self.ordner.join("chatgpt-abo");
        let _ = tokio::fs::create_dir_all(&work).await;
        let last = work.join("antwort.txt");
        let _ = tokio::fs::remove_file(&last).await;
        let mut c = command(&exe, &OPENAI_ENV);
        c.current_dir(&work)
            .env("NOVA_MCP_TOKEN", &z.token)
            .arg("exec")
            .args(["--skip-git-repo-check", "--ephemeral", "--color", "never", "--sandbox", "read-only"])
            .arg("-c")
            .arg(format!("mcp_servers.nova.url=http://127.0.0.1:{}/mcp", z.port))
            .arg("-c")
            .arg("mcp_servers.nova.bearer_token_env_var=NOVA_MCP_TOKEN")
            .arg("-c")
            .arg("approval_policy=never")
            // approval_policy gilt nur für Befehle, nicht für MCP-Werkzeuge: Ohne das bricht `codex exec` jeden Aufruf
            // von Novas Werkzeugen sofort ab („braucht eine Freigabe, die hier nicht verfügbar ist“). Die Wache prüft
            // Novas Werkzeuge ohnehin selbst.
            .arg("-c")
            .arg("mcp_servers.nova.default_tools_approval_mode=approve")
            .arg("-o")
            .arg(&last)
            .arg("-");
        let out = run_child(c, prompt, &stop).await?;
        let text = tokio::fs::read_to_string(&last).await.unwrap_or_default().trim().to_string();
        let log = String::from_utf8_lossy(&out.stderr).to_lowercase();
        if log.contains("mcp") && (log.contains("cancelled") || log.contains("canceled")) {
            return Err(AboError::Sonst("Codex hat Novas Werkzeuge abgebrochen (Freigabe)".into()));
        }
        if out.status.success() && !text.is_empty() {
            return Ok(text);
        }
        Err(classify(&format!("{} {}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout))))
    }
}

/// Antwort von `claude -p --output-format json` auswerten.
pub fn parse_output(stdout: &str, stderr: &str) -> Result<String, AboError> {
    let v = serde_json::from_str::<Value>(stdout.trim()).ok().or_else(|| {
        stdout.lines().rev().find(|l| l.trim_start().starts_with('{')).and_then(|l| serde_json::from_str(l).ok())
    });
    match v {
        Some(v) => {
            let text = v["result"].as_str().unwrap_or("").trim().to_string();
            // Claude Code durfte Novas Werkzeuge nicht benutzen: kein „ich darf nicht“ vorlesen, sondern als Fehler melden
            let verweigert = v["permission_denials"]
                .as_array()
                .is_some_and(|a| a.iter().any(|d| d["tool_name"].as_str().is_some_and(|n| n.starts_with("mcp__nova"))));
            if verweigert {
                return Err(AboError::Sonst("Claude Code hat Novas Werkzeuge nicht freigegeben".into()));
            }
            if v["is_error"] == true || v["subtype"].as_str().is_some_and(|s| s != "success") {
                if v["subtype"] == "error_max_turns" {
                    return Err(AboError::Sonst("zu viele Schritte".into()));
                }
                Err(classify(&format!("{text} {stderr}")))
            } else {
                Ok(text)
            }
        }
        None => Err(classify(&format!("{stdout} {stderr}"))),
    }
}

fn classify(t: &str) -> AboError {
    let l = t.to_lowercase();
    let short: String = t.trim().chars().take(200).collect();
    if l.contains("limit") && (l.contains("usage") || l.contains("reached") || l.contains("reset") || l.contains("hit")) {
        AboError::Limit(short)
    } else if l.contains("log in")
        || l.contains("login")
        || l.contains("not logged")
        || l.contains("authenticat")
        || l.contains("api key")
        || l.contains("credit balance")
        || l.contains("oauth")
    {
        AboError::Login
    } else {
        AboError::Sonst(if short.is_empty() { "keine Antwort".into() } else { short })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verweigerte_werkzeuge_sind_ein_fehler() {
        let out = r#"{"type":"result","subtype":"success","is_error":false,"result":"Ich komme nicht an Spotify ran, die PC-Werkzeuge brauchen eine Freigabe.","permission_denials":[{"tool_name":"mcp__nova__programm_starten","tool_use_id":"x","tool_input":{}}]}"#;
        assert!(matches!(parse_output(out, ""), Err(AboError::Sonst(_))));
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"result":"Spotify läuft.","permission_denials":[]}"#;
        assert_eq!(parse_output(ok, "").unwrap(), "Spotify läuft.");
    }

    struct Tools;

    #[async_trait]
    impl McpHandler for Tools {
        fn mcp_tools(&self) -> Vec<Value> {
            vec![json!({"name": "fakt_merken", "description": "Merkt", "input_schema": {"type": "object", "properties": {}}})]
        }
        async fn mcp_call(&self, name: &str, args: &Value) -> (Vec<Value>, bool) {
            (vec![json!({"type": "text", "text": format!("{name} {args}")})], false)
        }
    }

    #[tokio::test]
    async fn mcp_speaks_json_rpc() {
        let (s, r) = respond(&Tools, br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#).await;
        assert_eq!(s, 200);
        let r: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(respond(&Tools, br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).await.0, 202);
        let (_, r) = respond(&Tools, br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).await;
        let r: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(r["result"]["tools"][0]["name"], "fakt_merken");
        assert!(r["result"]["tools"][0]["inputSchema"].is_object());
        let (_, r) = respond(&Tools, br#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"fakt_merken","arguments":{"a":1}}}"#).await;
        let r: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(r["result"]["isError"], false);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().starts_with("fakt_merken"));
    }

    #[tokio::test]
    async fn mcp_needs_the_key_and_stays_local() {
        let z = serve(Arc::new(Tools)).await.unwrap();
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let send = |auth: String| {
            let body = body.to_string();
            async move {
                let mut s = tokio::net::TcpStream::connect(("127.0.0.1", z.port)).await.unwrap();
                let req = format!("POST /mcp HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                s.write_all(req.as_bytes()).await.unwrap();
                let mut out = String::new();
                s.read_to_string(&mut out).await.unwrap();
                out
            }
        };
        assert!(send(String::new()).await.starts_with("HTTP/1.1 401"));
        assert!(send("Authorization: Bearer falsch\r\n".into()).await.starts_with("HTTP/1.1 401"));
        let ok = send(format!("Authorization: Bearer {}\r\n", z.token)).await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("fakt_merken"));
    }

    #[test]
    fn output_is_understood() {
        assert_eq!(
            parse_output(r#"{"type":"result","subtype":"success","is_error":false,"result":" Erledigt. "}"#, ""),
            Ok("Erledigt.".into())
        );
        assert!(matches!(
            parse_output(r#"{"type":"result","subtype":"success","is_error":true,"result":"Claude AI usage limit reached|1762531200"}"#, ""),
            Err(AboError::Limit(_))
        ));
        assert_eq!(parse_output("", "Invalid API key · Please run /login"), Err(AboError::Login));
        assert!(matches!(parse_output("kaputt", ""), Err(AboError::Sonst(_))));
    }

    #[test]
    fn images_become_mcp_images() {
        let c = to_mcp_content(&json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}}]));
        assert_eq!(c[0], json!({"type": "image", "data": "QUJD", "mimeType": "image/png"}));
    }
}
