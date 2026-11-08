//! Damit das Handy Nova am PC immer erreicht:
//! - Nova startet mit Windows (Autostart beim Anmelden).
//! - Einmalig mit Admin-Rechten (eine Windows-Abfrage): Firewall für Port 7341 öffnen (auch alte Sperr-Regeln
//!   entfernen, die Windows anlegt, wenn man die Netzwerk-Abfrage wegklickt), Wake-on-LAN an der Netzwerkkarte
//!   einschalten und den Windows-Schnellstart ausschalten (sonst lässt sich der PC aus dem ausgeschalteten Zustand
//!   meist nicht wecken).

use std::path::Path;

/// Wird erhöht, wenn das Einrichtungs-Skript etwas Neues tun soll – dann läuft es noch einmal.
const SETUP_VERSION: u32 = 1;

fn marker(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(format!("pc-einrichtung-{SETUP_VERSION}.ok"))
}

pub fn setup_done(data_dir: &Path) -> bool {
    marker(data_dir).exists()
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn setup_script(exe: &str, marker: &str) -> String {
    format!(
        r#"$ErrorActionPreference = 'Continue'
$exe = {exe}
Remove-NetFirewallRule -DisplayName 'Nova Handy' -ErrorAction SilentlyContinue
New-NetFirewallRule -DisplayName 'Nova Handy' -Direction Inbound -Protocol TCP -LocalPort 7341 -Action Allow -Profile Any | Out-Null
New-NetFirewallRule -DisplayName 'Nova Handy' -Direction Inbound -Protocol UDP -LocalPort 7341 -Action Allow -Profile Any | Out-Null
Get-NetFirewallApplicationFilter -Program $exe -ErrorAction SilentlyContinue | Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object {{ $_.Action -eq 'Block' }} | Remove-NetFirewallRule -ErrorAction SilentlyContinue
Get-NetAdapter -Physical -ErrorAction SilentlyContinue | ForEach-Object {{
  try {{ Set-NetAdapterPowerManagement -Name $_.Name -WakeOnMagicPacket Enabled -ErrorAction Stop }} catch {{}}
  try {{ Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword '*WakeOnMagicPacket' -RegistryValue 1 -ErrorAction Stop }} catch {{}}
  try {{ Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'S5WakeOnLan' -RegistryValue 1 -ErrorAction Stop }} catch {{}}
  powercfg /deviceenablewake "$($_.InterfaceDescription)" 2>$null | Out-Null
}}
Set-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' -Name HiberbootEnabled -Value 0 -Type DWord -ErrorAction SilentlyContinue
New-Item -Force -ItemType File -Path {marker} | Out-Null
"#,
        exe = ps_quote(exe),
        marker = ps_quote(marker),
    )
}

#[cfg(windows)]
fn hidden(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

/// Trägt Nova in den Autostart ein (bei jedem Start, falls die exe woanders liegt).
#[cfg(windows)]
pub fn ensure_autostart() {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new("reg.exe");
    cmd.args([
        "add",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
        "/v",
        "Nova",
        "/t",
        "REG_SZ",
        "/d",
        &format!("\"{}\"", exe.display()),
        "/f",
    ]);
    hidden(&mut cmd);
    let _ = cmd.status();
}

#[cfg(not(windows))]
pub fn ensure_autostart() {}

/// Beendet andere laufende Nova-Prozesse (gleicher Programmname, nicht dieser hier).
#[cfg(windows)]
pub fn end_other_instances() {
    let Some(name) = std::env::current_exe().ok().and_then(|e| e.file_name().map(|n| n.to_string_lossy().to_string()))
    else {
        return;
    };
    let me = std::process::id();
    let mut cmd = std::process::Command::new("taskkill.exe");
    cmd.args(["/F", "/IM", &name, "/FI", &format!("PID ne {me}")]);
    hidden(&mut cmd);
    let _ = cmd.status();
}

#[cfg(not(windows))]
pub fn end_other_instances() {}

/// Startet das Einrichtungs-Skript mit Admin-Rechten (Windows fragt einmal nach).
#[cfg(windows)]
pub fn run_setup(data_dir: &Path) -> Result<(), String> {
    use base64::Engine;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = std::fs::create_dir_all(data_dir);
    let script = setup_script(&exe.display().to_string(), &marker(data_dir).display().to_string());
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let outer = format!(
        "Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-EncodedCommand','{encoded}'"
    );
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &outer]);
    hidden(&mut cmd);
    cmd.spawn().map_err(|e| format!("PowerShell startet nicht: {e}"))?;
    Ok(())
}

/// Automatisch anmelden nach dem Einschalten (für „PC per Handy einschalten“). Nova sieht das Passwort nie:
/// Windows-eigenes Werkzeug „Autologon“ von Microsoft (Sysinternals) öffnet sich, er tippt das Passwort dort
/// selbst ein, es wird verschlüsselt als LSA-Geheimnis abgelegt. Vorher wird „Nur Windows Hello“ abgeschaltet,
/// sonst ignoriert Windows die automatische Anmeldung. Abschalten geht im selben Fenster mit „Disable“.
#[cfg(windows)]
pub fn setup_autologon(data_dir: &Path) -> Result<(), String> {
    use base64::Engine;
    let _ = std::fs::create_dir_all(data_dir);
    let exe = data_dir.join("Autologon64.exe").display().to_string().replace('\'', "''");
    let script = format!(
        r#"$ErrorActionPreference = 'Continue'
$k = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\PasswordLess\Device'
if (-not (Test-Path $k)) {{ New-Item -Path $k -Force | Out-Null }}
New-ItemProperty -Path $k -Name DevicePasswordLessBuildVersion -Value 0 -PropertyType DWord -Force | Out-Null
# Nur in einen Ordner, in den ohne Admin-Rechte niemand schreiben kann: Sonst könnte ein Programm ohne Rechte
# die Datei zwischen Prüfung und Start austauschen und so Admin-Rechte bekommen.
$dir = Join-Path $env:ProgramFiles 'Nova\Autologon'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$exe = Join-Path $dir 'Autologon64.exe'
$cache = '{exe}'
if (-not (Test-Path $exe)) {{
  if (Test-Path $cache) {{ Copy-Item $cache $exe -Force }} else {{ Invoke-WebRequest -UseBasicParsing 'https://live.sysinternals.com/Autologon64.exe' -OutFile $exe }}
}}
$sig = Get-AuthenticodeSignature $exe
if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {{ Remove-Item $exe -Force; exit 1 }}
Start-Process $exe -ArgumentList '/accepteula'
"#
    );
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let outer = format!(
        "Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-EncodedCommand','{encoded}'"
    );
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &outer]);
    hidden(&mut cmd);
    cmd.spawn().map_err(|e| format!("PowerShell startet nicht: {e}"))?;
    Ok(())
}

#[cfg(not(windows))]
pub fn setup_autologon(_data_dir: &Path) -> Result<(), String> {
    Err("Nur unter Windows".into())
}

/// Öffnet ein Fenster, in dem Claude Code (offizieller Installer) installiert und mit seinem Claude-Abo angemeldet
/// wird. Er meldet sich dort selbst an; Nova sieht kein Passwort.
#[cfg(windows)]
pub fn claude_einrichten() -> Result<(), String> {
    use base64::Engine;
    let script = r#"$ErrorActionPreference = 'Continue'
$Host.UI.RawUI.WindowTitle = 'Nova: Claude-Abo verbinden'
# Nie über einen API-Schlüssel abrechnen: nur das Abo
Remove-Item Env:ANTHROPIC_API_KEY -ErrorAction SilentlyContinue
$c = (Get-Command claude -ErrorAction SilentlyContinue).Source
if (-not $c) { $p = Join-Path $env:USERPROFILE '.local\bin\claude.exe'; if (Test-Path $p) { $c = $p } }
if (-not $c) {
  Write-Host 'Installiere Claude Code ueber winget (Windows-Paketverwaltung) ...'
  winget install --id Anthropic.ClaudeCode -e --accept-package-agreements --accept-source-agreements
  $c = (Get-Command claude -ErrorAction SilentlyContinue).Source
  if (-not $c) { $p = Join-Path $env:USERPROFILE '.local\bin\claude.exe'; if (Test-Path $p) { $c = $p } }
  if (-not $c) {
    Write-Host 'Bitte Claude Code von der offiziellen Seite installieren, danach nochmal auf den Knopf in Nova klicken.'
    Start-Process 'https://docs.claude.com/de/docs/claude-code/setup'
    return
  }
}
Write-Host ''
Write-Host 'Gleich startet Claude Code. Melde dich mit deinem Claude-Konto (Max-Abo) an, NICHT mit einem API-Schluessel.'
Write-Host 'Falls es nicht von selbst fragt: /login tippen. Wenn alles fertig ist: /exit tippen und das Fenster schliessen.'
Write-Host ''
& $c
"#;
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    std::process::Command::new("cmd")
        .args(["/C", "start", "", "powershell.exe", "-NoExit", "-NoProfile", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Öffnet ein Fenster, in dem Codex (offizielle App von OpenAI) installiert und mit seinem ChatGPT-Konto
/// angemeldet wird. Er meldet sich selbst an; Nova sieht kein Passwort.
#[cfg(windows)]
pub fn chatgpt_einrichten() -> Result<(), String> {
    use base64::Engine;
    let script = r#"$ErrorActionPreference = 'Continue'
$Host.UI.RawUI.WindowTitle = 'Nova: ChatGPT-Abo verbinden'
# Nie über einen API-Schlüssel abrechnen: nur das ChatGPT-Abo
Remove-Item Env:OPENAI_API_KEY -ErrorAction SilentlyContinue
function Find-Codex { $c = (Get-Command codex -ErrorAction SilentlyContinue).Source; if ($c) { return $c }; $p = Join-Path $env:APPDATA 'npm\codex.cmd'; if (Test-Path $p) { return $p }; return $null }
$c = Find-Codex
if (-not $c) {
  Write-Host 'Installiere Codex (offizielle App von OpenAI) ...'
  if (Get-Command npm -ErrorAction SilentlyContinue) { npm install -g @openai/codex } else { winget install --id OpenAI.Codex -e --accept-package-agreements --accept-source-agreements }
  $env:Path = [Environment]::GetEnvironmentVariable('Path', 'User') + ';' + [Environment]::GetEnvironmentVariable('Path', 'Machine')
  $c = Find-Codex
  if (-not $c) {
    Write-Host 'Bitte Codex von der offiziellen Seite installieren, danach nochmal auf den Knopf in Nova klicken.'
    Start-Process 'https://developers.openai.com/codex/cli'
    return
  }
}
Write-Host ''
Write-Host 'Gleich oeffnet sich der Browser: Melde dich mit deinem ChatGPT-Konto (Pro) an, NICHT mit einem API-Schluessel.'
Write-Host 'Danach kannst du dieses Fenster schliessen.'
Write-Host ''
& $c login
"#;
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    std::process::Command::new("cmd")
        .args(["/C", "start", "", "powershell.exe", "-NoExit", "-NoProfile", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn chatgpt_einrichten() -> Result<(), String> {
    Err("Nur unter Windows".into())
}

#[cfg(not(windows))]
pub fn claude_einrichten() -> Result<(), String> {
    Err("Nur unter Windows".into())
}

#[cfg(not(windows))]
pub fn run_setup(_data_dir: &Path) -> Result<(), String> {
    Err("Nur unter Windows".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn script_quotes_paths() {
        let s = super::setup_script(r"C:\Users\O'Neil\Nova\nova.exe", r"C:\x\pc-einrichtung-1.ok");
        assert!(s.contains(r"$exe = 'C:\Users\O''Neil\Nova\nova.exe'"));
        assert!(s.contains("-LocalPort 7341"));
        assert!(s.contains("HiberbootEnabled"));
    }
}
