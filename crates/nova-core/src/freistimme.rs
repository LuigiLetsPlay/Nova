//! Kostenlose Stimme und Spracherkennung direkt auf dem PC (ohne Internet, ohne Limits), als Ersatz, wenn
//! ElevenLabs nicht geht (Schlüssel ungültig, Credits leer):
//! - Sprechen: Piper mit der deutschen Stimme „Thorsten“ (neuronal, klingt viel besser als die Windows-Stimme)
//! - Verstehen: whisper.cpp mit dem Modell „small“ (deutsch gut, läuft auf der CPU)
//!
//! Wird beim ersten Bedarf einmalig heruntergeladen (etwa 330 MB) und liegt dann in Novas Datenordner.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static DIR: OnceLock<PathBuf> = OnceLock::new();
static INSTALLING: AtomicBool = AtomicBool::new(false);
static INSTALL_ERROR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Stand für die Einstellungen: bereit / wird geladen / Fehler
pub fn status() -> String {
    if smart_app_control_on() {
        return "aus, weil Smart App Control an ist (Azure-Schlüssel eintragen)".into();
    }
    match (tts_ready(), stt_ready(), installing()) {
        (true, true, _) => "bereit".into(),
        (_, _, true) => "wird gerade heruntergeladen (einmalig, etwa 330 MB) …".into(),
        _ => {
            let e = INSTALL_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if e.is_empty() { "noch nicht eingerichtet".into() } else { format!("Einrichten fehlgeschlagen: {e}") }
        }
    }
}

/// Beim Start einmal setzen: <Datenordner>/sprache
pub fn set_dir(data_dir: &Path) {
    let _ = DIR.set(data_dir.join("sprache"));
}

fn dir() -> Option<&'static PathBuf> {
    DIR.get()
}

fn piper_exe() -> Option<PathBuf> {
    find(&dir()?.join("piper"), &["piper.exe"])
}
fn piper_voice() -> Option<PathBuf> {
    Some(dir()?.join("de_DE-thorsten-high.onnx")).filter(|p| p.exists() && p.with_extension("onnx.json").exists())
}
fn whisper_exe() -> Option<PathBuf> {
    find(&dir()?.join("whisper"), &["whisper-cli.exe", "main.exe"])
}
fn whisper_model() -> Option<PathBuf> {
    Some(dir()?.join("ggml-small-q5_1.bin")).filter(|p| p.metadata().is_ok_and(|m| m.len() > 100_000_000))
}

/// Datei mit einem der Namen irgendwo unter `root` (die Zip-Archive haben Unterordner).
fn find(root: &Path, names: &[&str]) -> Option<PathBuf> {
    for name in names {
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).ok()?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(name)) {
                    return Some(p);
                }
            }
        }
    }
    None
}

static BLOCKED: AtomicBool = AtomicBool::new(false);

/// Ist Windows „Smart App Control“ an? Dann blockiert Windows die unsignierten Programme Piper und whisper.cpp.
/// Nova lädt sie dann gar nicht erst und nimmt stattdessen Azure (Cloud) – so kommt keine Warnung.
pub fn smart_app_control_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    BLOCKED.load(Ordering::Relaxed)
        || *ON.get_or_init(|| {
            if !cfg!(windows) {
                return false;
            }
            hidden(std::process::Command::new("reg").args([
                "query",
                r"HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy",
                "/v",
                "VerifiedAndReputablePolicyState",
            ]))
            .output()
            .map(|o| sac_from_reg(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(false)
        })
}

/// „VerifiedAndReputablePolicyState    REG_DWORD    0x1“ -> an (0 = aus, 2 = nur Probebetrieb)
pub fn sac_from_reg(out: &str) -> bool {
    out.lines().any(|l| l.contains("VerifiedAndReputablePolicyState") && l.trim_end().ends_with("0x1"))
}

/// Windows hat das Programm blockiert (Fehler 4551 = Richtlinie zur Systemintegrität)?
fn note_block(e: &std::io::Error) {
    if e.raw_os_error() == Some(4551) {
        BLOCKED.store(true, Ordering::Relaxed);
    }
}

fn sac_error() -> anyhow::Error {
    anyhow::anyhow!(
        "Smart App Control lässt die kostenlose PC-Stimme nicht zu. Trag in den Einstellungen einen kostenlosen \
         Azure-Speech-Schlüssel ein, dann spricht und versteht Nova ohne Zusatzprogramme."
    )
}

pub fn tts_ready() -> bool {
    piper_exe().is_some() && piper_voice().is_some()
}
pub fn stt_ready() -> bool {
    whisper_exe().is_some() && whisper_model().is_some()
}
pub fn installing() -> bool {
    INSTALLING.load(Ordering::Relaxed)
}

const INSTALL_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$d = $env:NOVA_SPRACHE
New-Item -ItemType Directory -Force -Path $d | Out-Null
function Hole($url, $ziel) {
  if (Test-Path $ziel) { return }
  Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile "$ziel.teil"
  Move-Item -Force "$ziel.teil" $ziel
}
function Asset($api, $muster, $ersatz) {
  try {
    $r = Invoke-RestMethod -UseBasicParsing -Uri $api -Headers @{ 'User-Agent' = 'Nova' }
    $a = $r.assets | Where-Object { $_.name -match $muster } | Select-Object -First 1
    if ($a) { return $a.browser_download_url }
  } catch {}
  return $ersatz
}
# Piper (Stimme)
if (-not (Get-ChildItem -Recurse -Filter piper.exe -Path "$d\piper" -ErrorAction SilentlyContinue)) {
  $u = Asset 'https://api.github.com/repos/rhasspy/piper/releases/tags/2023.11.14-2' '^piper_windows_amd64\.zip$' 'https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip'
  Hole $u "$d\piper.zip"
  Expand-Archive -Force "$d\piper.zip" "$d\piper"
  Remove-Item "$d\piper.zip"
}
$hf = 'https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/de/de_DE/thorsten/high'
Hole "$hf/de_DE-thorsten-high.onnx.json" "$d\de_DE-thorsten-high.onnx.json"
Hole "$hf/de_DE-thorsten-high.onnx" "$d\de_DE-thorsten-high.onnx"
# whisper.cpp (Spracherkennung)
if (-not (Get-ChildItem -Recurse -Include whisper-cli.exe,main.exe -Path "$d\whisper" -ErrorAction SilentlyContinue)) {
  $u = Asset 'https://api.github.com/repos/ggml-org/whisper.cpp/releases/latest' '^whisper-bin-x64\.zip$' 'https://github.com/ggml-org/whisper.cpp/releases/download/v1.7.6/whisper-bin-x64.zip'
  Hole $u "$d\whisper.zip"
  Expand-Archive -Force "$d\whisper.zip" "$d\whisper"
  Remove-Item "$d\whisper.zip"
}
Hole 'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin' "$d\ggml-small-q5_1.bin"
'OK'
"#;

fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Im Hintergrund einrichten, falls noch nicht da (läuft nur einmal gleichzeitig).
pub fn ensure_installed() {
    if (tts_ready() && stt_ready()) || !cfg!(windows) || smart_app_control_on() {
        return;
    }
    let Some(d) = dir().cloned() else { return };
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        log::info!("Kostenlose Stimme und Spracherkennung werden eingerichtet …");
        let out = hidden(
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", INSTALL_PS])
                .env("NOVA_SPRACHE", &d),
        )
        .output();
        match out {
            Ok(o) if o.status.success() => log::info!("Kostenlose Sprache eingerichtet."),
            Ok(o) => {
                let e: String = String::from_utf8_lossy(&o.stderr).chars().take(300).collect();
                log::warn!("Kostenlose Sprache: {e}");
                *INSTALL_ERROR.lock().unwrap_or_else(|x| x.into_inner()) = e;
            }
            Err(e) => *INSTALL_ERROR.lock().unwrap_or_else(|x| x.into_inner()) = e.to_string(),
        }
        INSTALLING.store(false, Ordering::SeqCst);
    });
}

fn not_ready(what: &str) -> anyhow::Error {
    ensure_installed();
    if installing() {
        anyhow::anyhow!("Die kostenlose {what} wird gerade eingerichtet (einmalig, etwa 330 MB). Gleich geht es.")
    } else {
        anyhow::anyhow!("Die kostenlose {what} ist noch nicht eingerichtet.")
    }
}

/// Eindeutige temporäre WAV-Datei.
fn temp() -> PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("nova-{}-{n}.wav", std::process::id()))
}

/// Text -> WAV mit Piper.
pub async fn speak(text: &str) -> anyhow::Result<Vec<u8>> {
    if smart_app_control_on() {
        return Err(sac_error());
    }
    let (Some(exe), Some(voice)) = (piper_exe(), piper_voice()) else { return Err(not_ready("Stimme")) };
    let text = text.to_string();
    tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        use std::io::Write;
        let out = temp();
        let mut child = hidden(
            std::process::Command::new(&exe)
                .arg("--model")
                .arg(&voice)
                .arg("--output_file")
                .arg(&out)
                .current_dir(exe.parent().unwrap_or(Path::new(".")))
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped()),
        )
        .spawn()
        .inspect_err(note_block)?;
        child.stdin.take().map(|mut i| i.write_all(text.replace('\n', " ").as_bytes()));
        let o = child.wait_with_output()?;
        let wav = std::fs::read(&out);
        let _ = std::fs::remove_file(&out);
        anyhow::ensure!(o.status.success(), "Piper: {}", String::from_utf8_lossy(&o.stderr).chars().take(200).collect::<String>());
        Ok(wav?)
    })
    .await?
}

/// 16-kHz-Mono-Aufnahme -> Text mit whisper.cpp.
pub async fn transcribe(pcm: &[i16], language: &str) -> anyhow::Result<String> {
    if smart_app_control_on() {
        return Err(sac_error());
    }
    let (Some(exe), Some(model)) = (whisper_exe(), whisper_model()) else { return Err(not_ready("Spracherkennung")) };
    let samples: Vec<f32> = pcm.iter().map(|s| *s as f32 / 32768.0).collect();
    let lang = if language.is_empty() { "de".to_string() } else { language.to_string() };
    tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        let wav = temp();
        std::fs::write(&wav, crate::hearing::wav(&samples))?;
        let threads = std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4).to_string();
        let o = hidden(
            std::process::Command::new(&exe)
                .arg("-m")
                .arg(&model)
                .arg("-f")
                .arg(&wav)
                .args(["-l", &lang, "-nt", "-np", "-t", &threads])
                .current_dir(exe.parent().unwrap_or(Path::new("."))),
        )
        .output();
        let _ = std::fs::remove_file(&wav);
        let o = o.inspect_err(note_block)?;
        anyhow::ensure!(o.status.success(), "Whisper: {}", String::from_utf8_lossy(&o.stderr).chars().take(200).collect::<String>());
        Ok(clean(&String::from_utf8_lossy(&o.stdout)))
    })
    .await?
}

/// Whisper schreibt bei Stille gern Platzhalter wie „[Musik]“ oder „(Untertitel …)“.
pub fn clean(out: &str) -> String {
    let text = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    let lower = text.to_lowercase();
    if (text.starts_with('[') && text.ends_with(']'))
        || (text.starts_with('(') && text.ends_with(')'))
        || lower.contains("untertitel")
        || lower.contains("copyright")
    {
        return String::new();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_and_finds() {
        assert_eq!(clean(" Nova, wie spät ist es?\n"), "Nova, wie spät ist es?");
        assert_eq!(clean("[Musik]"), "");
        assert!(sac_from_reg("    VerifiedAndReputablePolicyState    REG_DWORD    0x1\r\n"));
        assert!(!sac_from_reg("    VerifiedAndReputablePolicyState    REG_DWORD    0x0"));
        assert!(!sac_from_reg("    VerifiedAndReputablePolicyState    REG_DWORD    0x2"));
        assert_eq!(clean("Untertitel im Auftrag des ZDF"), "");
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/Release")).unwrap();
        std::fs::write(d.path().join("a/Release/whisper-cli.exe"), b"x").unwrap();
        assert!(find(d.path(), &["whisper-cli.exe", "main.exe"]).unwrap().ends_with("whisper-cli.exe"));
        assert!(find(d.path(), &["piper.exe"]).is_none());
    }
}
