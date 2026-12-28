//! Laufwerke und Ordner: was liegt wo, was ist groß, was darf weg.
//!
//! Das Zählen läuft direkt im Programm (kein Skript), mit einem Zeitlimit: Ein ganzes Laufwerk kann Millionen
//! Dateien haben. Ist die Zeit um, kommt das bis dahin Gezählte zurück und `unvollstaendig` ist gesetzt.
//! Gelöscht wird hier nichts – nur geprüft, was Nova nie anfassen darf ([`geschuetzt`]).

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Eintrag {
    pub name: String,
    pub pfad: String,
    pub bytes: u64,
    pub ordner: bool,
    /// Tage seit der letzten Änderung (None = unbekannt)
    pub alter_tage: Option<u64>,
    pub geschuetzt: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct OrdnerGroessen {
    pub bytes: u64,
    pub dateien: u64,
    pub unvollstaendig: bool,
    /// Ordner, in die Nova nicht hineinsehen durfte
    pub gesperrt: u64,
    pub kinder: Vec<Eintrag>,
    pub groesste: Vec<Eintrag>,
}

fn alter_tage(m: &std::fs::Metadata) -> Option<u64> {
    let t = m.modified().ok()?;
    Some(SystemTime::now().duration_since(t).ok()?.as_secs() / 86_400)
}

/// Pfad für den Vergleich: klein, mit `\`, ohne Schrägstrich am Ende.
fn glatt(p: &str) -> String {
    p.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Darf Nova das nie löschen? Windows, Programme, Laufwerks- und Profilwurzeln, Novas eigene Daten.
pub fn geschuetzt(pfad: &str) -> bool {
    let p = glatt(pfad);
    // Laufwerkswurzel („c:“) oder gar kein richtiger Pfad
    if p.len() <= 2 || !p.contains('\\') {
        return true;
    }
    let ohne_lw = p.get(2..).unwrap_or("");
    const WURZELN: [&str; 9] = [
        "\\windows",
        "\\program files",
        "\\program files (x86)",
        "\\programdata",
        "\\$recycle.bin",
        "\\system volume information",
        "\\recovery",
        "\\boot",
        "\\efi",
    ];
    if WURZELN.iter().any(|w| ohne_lw == *w || ohne_lw.starts_with(&format!("{w}\\"))) {
        return true;
    }
    if ["\\pagefile.sys", "\\hiberfil.sys", "\\swapfile.sys"].contains(&ohne_lw) {
        return true;
    }
    // \Users, \Users\<name> und die festen Ordner direkt darunter
    let teile: Vec<&str> = ohne_lw.split('\\').filter(|t| !t.is_empty()).collect();
    if teile.first() == Some(&"users") || teile.first() == Some(&"benutzer") {
        if teile.len() <= 2 {
            return true;
        }
        if teile.len() == 3 && ["appdata", "desktop", "documents", "downloads", "pictures", "videos", "music", "onedrive"].contains(&teile[2]) {
            return true;
        }
        // Novas eigene Daten und alles Versteckte der Programme
        if teile.get(2) == Some(&"appdata") && (teile.len() <= 4 || p.contains("de.varo.nova")) {
            return true;
        }
    }
    false
}

struct Zaehler {
    ende: Instant,
    dateien: u64,
    gesperrt: u64,
    abgebrochen: bool,
    groesste: Vec<Eintrag>,
}

impl Zaehler {
    fn merke_grosse(&mut self, e: Eintrag) {
        const N: usize = 15;
        if self.groesste.len() < N || self.groesste.last().is_some_and(|l| e.bytes > l.bytes) {
            self.groesste.push(e);
            self.groesste.sort_by(|a, b| b.bytes.cmp(&a.bytes));
            self.groesste.truncate(N);
        }
    }

    /// Größe eines Ordners samt allem darin. Verknüpfungen (Junctions/Symlinks) werden nicht verfolgt.
    fn ordner(&mut self, dir: &Path, tiefe: usize) -> u64 {
        if Instant::now() >= self.ende {
            self.abgebrochen = true;
            return 0;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            self.gesperrt += 1;
            return 0;
        };
        let mut summe = 0;
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if tiefe < 64 {
                    summe += self.ordner(&e.path(), tiefe + 1);
                }
            } else if let Ok(m) = e.metadata() {
                self.dateien += 1;
                summe += m.len();
                if m.len() >= 50 * 1024 * 1024 {
                    let pfad = e.path().to_string_lossy().into_owned();
                    self.merke_grosse(Eintrag {
                        name: e.file_name().to_string_lossy().into_owned(),
                        geschuetzt: geschuetzt(&pfad),
                        pfad,
                        bytes: m.len(),
                        ordner: false,
                        alter_tage: alter_tage(&m),
                    });
                }
            }
            if self.abgebrochen {
                break;
            }
        }
        summe
    }
}

/// Was in `pfad` wie viel Platz braucht (direkte Kinder, nach Größe), plus die größten Dateien darunter.
pub fn ordner_groessen(pfad: &str, limit: Duration) -> Result<OrdnerGroessen, String> {
    let wurzel = PathBuf::from(pfad.trim());
    let rd = std::fs::read_dir(&wurzel).map_err(|e| format!("„{pfad}“ lässt sich nicht lesen: {e}"))?;
    let mut z = Zaehler { ende: Instant::now() + limit, dateien: 0, gesperrt: 0, abgebrochen: false, groesste: vec![] };
    let mut out = OrdnerGroessen::default();
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let p = e.path();
        let pfad_text = p.to_string_lossy().into_owned();
        let m = e.metadata().ok();
        let bytes = if ft.is_dir() {
            z.ordner(&p, 0)
        } else {
            z.dateien += 1;
            m.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        out.kinder.push(Eintrag {
            name: e.file_name().to_string_lossy().into_owned(),
            geschuetzt: geschuetzt(&pfad_text),
            pfad: pfad_text,
            bytes,
            ordner: ft.is_dir(),
            alter_tage: m.as_ref().and_then(alter_tage),
        });
    }
    out.kinder.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out.kinder.truncate(200);
    out.bytes = out.kinder.iter().map(|k| k.bytes).sum();
    out.dateien = z.dateien;
    out.gesperrt = z.gesperrt;
    out.unvollstaendig = z.abgebrochen;
    out.groesste = z.groesste;
    Ok(out)
}

/// Nur die Gesamtgröße eines Ordners in Bytes (für „Deine Ordner“).
pub fn groesse(pfad: &Path, limit: Duration) -> u64 {
    let mut z = Zaehler { ende: Instant::now() + limit, dateien: 0, gesperrt: 0, abgebrochen: false, groesste: vec![] };
    z.ordner(pfad, 0)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Belegt {
    pub name: String,
    /// Laufwerksbuchstabe, z. B. "D"
    pub laufwerk: String,
    pub gb: f64,
}

fn gb(bytes: u64) -> f64 {
    (bytes as f64 / 1_073_741_824.0 * 10.0).round() / 10.0
}

fn laufwerk_von(pfad: &str) -> String {
    pfad.chars().next().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_uppercase().to_string()).unwrap_or_default()
}

/// Liest einen Wert `"schluessel"  "wert"` aus Valves Textformat (vdf/acf).
fn vdf_werte<'a>(text: &'a str, schluessel: &str) -> Vec<&'a str> {
    let such = format!("\"{schluessel}\"");
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let rest = l.strip_prefix(&such)?.trim();
            rest.strip_prefix('"')?.strip_suffix('"')
        })
        .collect()
}

/// Die Steam-Bibliotheken dieses PCs aus `libraryfolders.vdf`.
pub fn steam_bibliotheken(vdf: &str) -> Vec<PathBuf> {
    vdf_werte(vdf, "path").into_iter().map(|p| PathBuf::from(p.replace("\\\\", "\\"))).collect()
}

/// Alle installierten Steam-Spiele mit ihrer Größe, größte zuerst.
pub fn steam_spiele(bibliotheken: &[PathBuf]) -> Vec<Belegt> {
    let mut out = Vec::new();
    for b in bibliotheken {
        let apps = b.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&apps) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
            let name = vdf_werte(&t, "name").first().copied().unwrap_or("").to_string();
            let bytes: u64 = vdf_werte(&t, "SizeOnDisk").first().and_then(|s| s.parse().ok()).unwrap_or(0);
            if !name.is_empty() && bytes > 0 && !name.starts_with("Steamworks") {
                out.push(Belegt { name, laufwerk: laufwerk_von(&b.to_string_lossy()), gb: gb(bytes) });
            }
        }
    }
    out.sort_by(|a, b| b.gb.partial_cmp(&a.gb).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Seine eigenen Ordner (Downloads, Videos …) mit Größe. `profil` = z. B. C:\Users\varo.
pub fn eigene_ordner(profil: &Path, limit: Duration) -> Vec<Belegt> {
    let ende = Instant::now() + limit;
    ["Downloads", "Videos", "Documents", "Pictures", "Desktop", "Music"]
        .iter()
        .filter_map(|n| {
            let p = profil.join(n);
            let rest = ende.saturating_duration_since(Instant::now());
            (p.is_dir() && !rest.is_zero()).then(|| Belegt {
                name: match *n {
                    "Documents" => "Dokumente".into(),
                    "Pictures" => "Bilder".into(),
                    "Music" => "Musik".into(),
                    x => x.to_string(),
                },
                laufwerk: laufwerk_von(&p.to_string_lossy()),
                gb: gb(groesse(&p, rest)),
            })
        })
        .collect()
}

/// Wie viel Platz frei wird, als Text („3,2 GB“).
pub fn groesse_text(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0).replace('.', ",")
    } else {
        format!("{} MB", (bytes / 1_048_576).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schutz_greift_bei_system_und_wurzeln() {
        for p in ["C:\\", "C:", "D:\\", "C:\\Windows", "C:\\Windows\\System32\\x.dll", "C:\\Program Files\\Steam", "C:\\Users", "C:\\Users\\varo", "C:\\Users\\varo\\Downloads", "C:\\Users\\varo\\AppData\\Roaming\\de.varo.nova\\nova.db", "C:\\pagefile.sys", "c:/programdata/x", "Downloads"] {
            assert!(geschuetzt(p), "{p} müsste geschützt sein");
        }
        for p in ["C:\\Users\\varo\\Downloads\\film.mkv", "D:\\Clips\\alt", "D:\\Spiele\\Rest", "C:\\Users\\varo\\Videos\\Aufnahmen\\a.mp4", "E:\\Backup.zip"] {
            assert!(!geschuetzt(p), "{p} dürfte weg");
        }
    }

    #[test]
    fn zaehlt_ordner_und_findet_grosse_dateien() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/b/gross.bin"), vec![0u8; 3000]).unwrap();
        std::fs::write(d.path().join("a/klein.txt"), vec![0u8; 10]).unwrap();
        std::fs::write(d.path().join("einzeln.txt"), vec![0u8; 500]).unwrap();
        let r = ordner_groessen(&d.path().to_string_lossy(), Duration::from_secs(10)).unwrap();
        assert_eq!((r.bytes, r.dateien, r.unvollstaendig), (3510, 3, false));
        assert_eq!(r.kinder[0].name, "a");
        assert!(r.kinder[0].ordner && r.kinder[0].bytes == 3010);
        assert_eq!(r.kinder[1].alter_tage, Some(0));
        assert_eq!(groesse(d.path(), Duration::from_secs(5)), 3510);
        assert!(ordner_groessen("/gibt/es/nicht", Duration::from_secs(1)).is_err());
        // Zeit schon um: ehrlich als unvollständig melden
        assert!(ordner_groessen(&d.path().to_string_lossy(), Duration::ZERO).unwrap().unvollstaendig);
    }

    #[test]
    fn liest_steam_bibliothek() {
        let d = tempfile::tempdir().unwrap();
        let lib = d.path().join("SteamLibrary");
        std::fs::create_dir_all(lib.join("steamapps")).unwrap();
        std::fs::write(
            lib.join("steamapps/appmanifest_271590.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\t\"271590\"\n\t\"name\"\t\t\"Grand Theft Auto V\"\n\t\"SizeOnDisk\"\t\t\"118111600640\"\n}\n",
        )
        .unwrap();
        let vdf = format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n", lib.to_string_lossy().replace('\\', "\\\\"));
        let libs = steam_bibliotheken(&vdf);
        assert_eq!(libs, vec![lib]);
        let s = steam_spiele(&libs);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].name.as_str(), s[0].gb), ("Grand Theft Auto V", 110.0));
        assert_eq!(groesse_text(3_435_973_837), "3,2 GB");
        assert_eq!(laufwerk_von("d:\\x"), "D");
    }
}
