//! Programme sofort finden und öffnen – ohne KI-Runde, ohne Maus.
//!
//! „Nova, öffne Steam“ soll in Millisekunden gehen. Dafür kennt Nova alle Einträge des Startmenüs (Verknüpfungen)
//! und die Store-Apps (`Get-StartApps`) und sucht den passendsten Namen. Dieses Modul enthält nur das Finden;
//! das Starten macht das Programm selbst.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Programm {
    pub name: String,
    /// Verknüpfungsdatei, Adresse wie `spotify:` oder `shell:AppsFolder\…`
    pub ziel: String,
}

/// Für den Vergleich: klein, ohne Sonderzeichen, Umlaute vereinheitlicht.
pub fn norm(s: &str) -> String {
    let s = s.to_lowercase().replace('ä', "ae").replace('ö', "oe").replace('ü', "ue").replace('ß', "ss");
    let s: String = s.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Einträge, die niemand mit „öffne X“ meint.
fn unerwuenscht(name: &str) -> bool {
    let n = norm(name);
    ["uninstall", "deinstall", "readme", "license", "lizenz", "hilfe", "help", "website", "release notes", "documentation", "dokumentation", "entfernen"]
        .iter()
        .any(|w| n.contains(w))
}

/// Die Startmenü-Ordner dieses PCs.
pub fn startmenue_ordner() -> Vec<PathBuf> {
    ["PROGRAMDATA", "APPDATA"]
        .iter()
        .filter_map(|v| std::env::var_os(v))
        .map(|p| PathBuf::from(p).join("Microsoft").join("Windows").join("Start Menu").join("Programs"))
        .chain(std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop")))
        .chain(std::env::var_os("PUBLIC").map(|p| PathBuf::from(p).join("Desktop")))
        .collect()
}

/// Alle Verknüpfungen in den Ordnern (höchstens 4 Ebenen tief).
pub fn sammeln(ordner: &[PathBuf]) -> Vec<Programm> {
    fn rec(dir: &Path, tiefe: usize, out: &mut Vec<Programm>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if tiefe < 4 {
                    rec(&p, tiefe + 1, out);
                }
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms") {
                continue;
            }
            let Some(name) = p.file_stem().and_then(|x| x.to_str()) else { continue };
            if !unerwuenscht(name) {
                out.push(Programm { name: name.to_string(), ziel: p.to_string_lossy().into_owned() });
            }
        }
    }
    let mut out = Vec::new();
    for o in ordner {
        rec(o, 0, &mut out);
    }
    out
}

/// Wie gut passt `name` zum Wunsch? 0 = gar nicht.
fn punkte(wunsch: &str, name: &str) -> u32 {
    let (w, n) = (norm(wunsch), norm(name));
    if w.is_empty() || n.is_empty() {
        return 0;
    }
    let kurz = 60u32.saturating_sub(n.len() as u32); // bei Gleichstand der kürzere Name
    if n == w {
        return 1000;
    }
    let (wz, nz) = (w.replace(' ', ""), n.replace(' ', ""));
    if wz == nz {
        return 950;
    }
    if n.starts_with(&format!("{w} ")) {
        return 800 + kurz;
    }
    let woerter: Vec<&str> = n.split(' ').collect();
    let w_woerter: Vec<&str> = w.split(' ').collect();
    if w_woerter.iter().all(|x| woerter.contains(x)) {
        return 700 + kurz;
    }
    if nz.starts_with(&wz) && wz.len() >= 3 {
        return 600 + kurz;
    }
    if nz.contains(&wz) && wz.len() >= 4 {
        return 400 + kurz;
    }
    // alle Wörter des Wunsches als Wortanfang (z. B. „epic“ → „Epic Games Launcher“)
    if w_woerter.iter().all(|x| x.len() >= 3 && woerter.iter().any(|y| y.starts_with(x))) {
        return 300 + kurz;
    }
    0
}

/// Das passendste Programm zum gesprochenen Namen.
pub fn beste<'a>(wunsch: &str, liste: &'a [Programm]) -> Option<&'a Programm> {
    liste
        .iter()
        .map(|p| (punkte(wunsch, &p.name), p))
        .filter(|(s, _)| *s > 0)
        .max_by_key(|(s, _)| *s)
        .map(|(_, p)| p)
}

/// Liest die Ausgabe von `Get-StartApps | ConvertTo-Json` (Store-Apps und alles andere im Startmenü).
pub fn aus_startapps(json: &str) -> Vec<Programm> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).unwrap_or(serde_json::Value::Null);
    let arr = match v {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Object(_) => vec![v],
        _ => vec![],
    };
    arr.iter()
        .filter_map(|e| {
            let name = e.get("Name")?.as_str()?.trim();
            let id = e.get("AppID")?.as_str()?.trim();
            (!name.is_empty() && !id.is_empty() && !unerwuenscht(name))
                .then(|| Programm { name: name.to_string(), ziel: format!("shell:AppsFolder\\{id}") })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: &str) -> Programm {
        Programm { name: n.into(), ziel: n.into() }
    }

    #[test]
    fn findet_das_gemeinte_programm() {
        let l = vec![p("Steam"), p("Steam Support Center"), p("Epic Games Launcher"), p("Discord"), p("OBS Studio (64bit)"), p("Visual Studio Code"), p("Spotify")];
        assert_eq!(beste("steam", &l).unwrap().name, "Steam");
        assert_eq!(beste("Epic Games", &l).unwrap().name, "Epic Games Launcher");
        assert_eq!(beste("epic", &l).unwrap().name, "Epic Games Launcher");
        assert_eq!(beste("obs", &l).unwrap().name, "OBS Studio (64bit)");
        assert_eq!(beste("vs code", &l).map(|x| x.name.as_str()), None);
        assert_eq!(beste("visual studio", &l).unwrap().name, "Visual Studio Code");
        assert_eq!(beste("Spotifi", &l), None);
        assert_eq!(beste("", &l), None);
    }

    #[test]
    fn sammelt_verknuepfungen_ohne_muell() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("Steam")).unwrap();
        for f in ["Steam/Steam.lnk", "Steam/Uninstall Steam.lnk", "Discord.lnk", "notiz.txt"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let mut namen: Vec<String> = sammeln(&[d.path().to_path_buf()]).into_iter().map(|x| x.name).collect();
        namen.sort();
        assert_eq!(namen, ["Discord", "Steam"]);
    }

    #[test]
    fn liest_startapps() {
        let l = aus_startapps(r#"[{"Name":"Spotify","AppID":"SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"},{"Name":"Rechner","AppID":"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"}]"#);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].ziel, "shell:AppsFolder\\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify");
        assert_eq!(aus_startapps(r#"{"Name":"X","AppID":"y"}"#).len(), 1);
        assert!(aus_startapps("kaputt").is_empty());
    }
}
