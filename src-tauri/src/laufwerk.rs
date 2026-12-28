//! Laufwerke für die Bühne („zeig mir meine Laufwerke“): Belegung, was wo liegt, Ordner durchstöbern, Papierkorb.

use crate::CmdResult;
use nova_core::dateien::{self, Belegt, OrdnerGroessen};
use nova_core::tools::skills::{PowerShell, ScriptRunner};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

/// PowerShell gibt manchmal Vorspann (BOM, Warnungen) vor dem JSON aus: das JSON herausholen.
pub fn json_lesen(text: &str) -> Value {
    let start = text.find(['[', '{']);
    let ende = text.rfind([']', '}']);
    match (start, ende) {
        (Some(a), Some(b)) if b > a => serde_json::from_str(&text[a..=b]).unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

/// Eine Liste aus PowerShell: ein einzelnes Objekt kommt ohne Klammern an.
fn als_liste(v: Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a,
        Value::Object(_) => vec![v],
        _ => vec![],
    }
}

const PS_LAUFWERKE: &str = r#"
$sys = "$env:SystemDrive".Substring(0,1)
Get-Volume | Where-Object { $_.DriveLetter -and $_.DriveType -eq 'Fixed' -and $_.Size -gt 0 } | ForEach-Object {
  $p = Get-Partition -DriveLetter $_.DriveLetter -ErrorAction SilentlyContinue | Select-Object -First 1
  $d = if ($p) { Get-PhysicalDisk -ErrorAction SilentlyContinue | Where-Object { $_.DeviceId -eq "$($p.DiskNumber)" } | Select-Object -First 1 }
  [pscustomobject]@{
    buchstabe  = "$($_.DriveLetter)"
    name       = "$($_.FileSystemLabel)"
    groesse_gb = [math]::Round($_.Size / 1GB, 1)
    frei_gb    = [math]::Round($_.SizeRemaining / 1GB, 1)
    typ        = if ($d) { "$($d.MediaType)" } else { "?" }
    modell     = if ($d) { "$($d.FriendlyName)" } else { "" }
    system     = ("$($_.DriveLetter)" -eq $sys)
  }
} | ConvertTo-Json -Compress
"#;

/// Windows nennt den Typ „SSD“, „HDD“ oder „Unspecified“ – Unbekanntes bleibt ehrlich „?“.
fn typ_sauber(v: &mut Value) {
    let t = v["typ"].as_str().unwrap_or("?").to_uppercase();
    v["typ"] = json!(if t == "SSD" || t == "HDD" { t } else { "?".into() });
}

#[tauri::command]
pub async fn laufwerke() -> CmdResult<Vec<Value>> {
    let out = tokio::task::spawn_blocking(|| PowerShell.run(PS_LAUFWERKE, "{}", Duration::from_secs(25)))
        .await
        .map_err(|e| e.to_string())??;
    let mut l = als_liste(json_lesen(&out));
    if l.is_empty() {
        return Err("Windows hat keine Laufwerke gemeldet.".into());
    }
    l.iter_mut().for_each(typ_sauber);
    Ok(l)
}

const PS_PROGRAMME: &str = r#"
$wege = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*'
Get-ItemProperty $wege -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName -and $_.EstimatedSize -gt 0 -and $_.DisplayName -notmatch '^Steam App ' } |
  ForEach-Object {
    $ort = "$($_.InstallLocation)"
    [pscustomobject]@{ name = "$($_.DisplayName)"; laufwerk = if ($ort.Length -ge 2 -and $ort[1] -eq ':') { $ort.Substring(0,1).ToUpper() } else { "$env:SystemDrive".Substring(0,1) }; gb = [math]::Round($_.EstimatedSize / 1MB, 1) }
  } | Sort-Object gb -Descending | Select-Object -First 400 | ConvertTo-Json -Compress
"#;

fn steam_vdf() -> Option<String> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(|v| std::env::var_os(v))
        .map(|p| PathBuf::from(p).join("Steam").join("steamapps").join("libraryfolders.vdf"))
        .find_map(|p| std::fs::read_to_string(p).ok())
}

/// Was auf den Laufwerken liegt: Steam-Spiele, installierte Programme, seine eigenen Ordner.
#[tauri::command]
pub async fn laufwerk_inhalt() -> CmdResult<Value> {
    tokio::task::spawn_blocking(|| {
        let spiele: Vec<Belegt> = steam_vdf().map(|v| dateien::steam_spiele(&dateien::steam_bibliotheken(&v))).unwrap_or_default();
        let programme = PowerShell
            .run(PS_PROGRAMME, "{}", Duration::from_secs(30))
            .map(|o| als_liste(json_lesen(&o)))
            .unwrap_or_default();
        let ordner = std::env::var_os("USERPROFILE")
            .map(|p| dateien::eigene_ordner(&PathBuf::from(p), Duration::from_secs(40)))
            .unwrap_or_default();
        json!({"spiele": spiele, "programme": programme, "ordner": ordner})
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn ordner_groessen(pfad: String) -> CmdResult<OrdnerGroessen> {
    tokio::task::spawn_blocking(move || dateien::ordner_groessen(&pfad, Duration::from_secs(110)))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn papierkorb(pfad: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    // Doppelt null-terminierte Liste (hier: ein Pfad)
    let mut von: Vec<u16> = pfad.encode_utf16().collect();
    von.extend([0, 0]);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = von.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("Windows hat abgelehnt (Fehler {code}) – vielleicht ist die Datei gerade offen."));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("abgebrochen".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn papierkorb(_: &str) -> Result<(), String> {
    Err("Den Papierkorb gibt es nur unter Windows.".into())
}

/// Schiebt Dateien/Ordner in den Papierkorb (nie endgültig löschen). Geschütztes bleibt stehen.
pub fn in_den_papierkorb(pfade: &[String]) -> Value {
    let (mut ok, mut fehler, mut bytes) = (Vec::new(), Vec::new(), 0u64);
    for p in pfade.iter().take(50) {
        let pfad = std::path::Path::new(p);
        if dateien::geschuetzt(p) {
            fehler.push(format!("{p}: gehört zu Windows, Programmen oder deinem Profil – das lasse ich stehen."));
            continue;
        }
        if !pfad.is_absolute() || !pfad.exists() {
            fehler.push(format!("{p}: gibt es nicht."));
            continue;
        }
        let groesse = if pfad.is_dir() {
            dateien::groesse(pfad, Duration::from_secs(20))
        } else {
            pfad.metadata().map(|m| m.len()).unwrap_or(0)
        };
        match papierkorb(p) {
            Ok(()) => {
                bytes += groesse;
                ok.push(p.clone());
            }
            Err(e) => fehler.push(format!("{p}: {e}")),
        }
    }
    json!({"ok": ok, "fehler": fehler, "frei": dateien::groesse_text(bytes)})
}

#[tauri::command]
pub async fn in_papierkorb(pfade: Vec<String>) -> CmdResult<Value> {
    let r = tokio::task::spawn_blocking(move || in_den_papierkorb(&pfade)).await.map_err(|e| e.to_string())?;
    if let Some(n) = r["ok"].as_array().filter(|a| !a.is_empty()) {
        crate::schnell::protokoll("werkzeug", &format!("In den Papierkorb: {}", n.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_aus_powershell() {
        assert_eq!(json_lesen("\u{feff}WARNUNG: x\r\n[{\"a\":1}]\r\n")[0]["a"], 1);
        assert_eq!(als_liste(json_lesen("{\"buchstabe\":\"C\"}")).len(), 1);
        assert!(als_liste(json_lesen("nichts")).is_empty());
        let mut v = json!({"typ": "Unspecified"});
        typ_sauber(&mut v);
        assert_eq!(v["typ"], "?");
        let mut v = json!({"typ": "ssd"});
        typ_sauber(&mut v);
        assert_eq!(v["typ"], "SSD");
    }

    #[test]
    fn papierkorb_laesst_geschuetztes_stehen() {
        let r = in_den_papierkorb(&["C:\\Windows".into(), "C:\\Users\\varo\\Downloads".into(), "relativ.txt".into()]);
        assert!(r["ok"].as_array().unwrap().is_empty());
        assert_eq!(r["fehler"].as_array().unwrap().len(), 3);
    }
}
