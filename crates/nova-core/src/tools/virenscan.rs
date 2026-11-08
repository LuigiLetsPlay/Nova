//! Virenscan und Webseiten-Check.
//! `virenscan`: prüft Dateien oder Ordner mit dem eingebauten Windows Defender (kostenlos, keine Daten nach draußen).
//! `webseite_pruefen`: sucht Warnzeichen für Scam/Phishing/Downloads in einer Adresse und der Seite selbst
//! und lässt den Seiten-Text unter Windows zusätzlich vom Defender prüfen. Nichts davon wird ausgeführt.

use super::{arg_str, tool, Plugin, ToolError};
use serde_json::{json, Value};
use std::time::Duration;

pub struct VirenscanPlugin;

const MARKEN: &[&str] = &[
    "paypal", "amazon", "microsoft", "apple", "google", "sparkasse", "volksbank", "postbank", "commerzbank",
    "deutschebank", "dkb", "ing", "n26", "dhl", "hermes", "dpd", "netflix", "steam", "steamcommunity", "discord",
    "instagram", "facebook", "whatsapp", "ebay", "klarna", "telekom", "vodafone", "epicgames", "roblox", "twitch",
    "binance", "coinbase", "elster", "zalando", "spotify",
];

/// Eigene Domains der Marken, die anders heißen.
const EIGENE: &[&str] = &[
    "microsoftonline", "office", "live", "outlook", "googleusercontent", "googleapis", "gstatic", "youtube",
    "amazonaws", "paypalobjects", "steampowered", "steamstatic", "discordapp", "fbcdn", "icloud",
];

const TLD_RISKANT: &[&str] = &[
    "zip", "mov", "xyz", "top", "click", "tk", "ml", "ga", "cf", "gq", "icu", "cyou", "rest", "buzz", "monster",
    "sbs", "cfd", "lol", "shop", "online", "site", "fun",
];

const KURZLINKS: &[&str] = &["bit.ly", "tinyurl.com", "t.co", "goo.gl", "is.gd", "cutt.ly", "rb.gy", "shorturl.at", "t.ly"];

const PROGRAMM_ENDUNGEN: &[&str] = &[
    ".exe", ".scr", ".bat", ".cmd", ".msi", ".ps1", ".vbs", ".js", ".jar", ".apk", ".hta", ".lnk", ".iso", ".zip",
    ".rar", ".7z",
];

const SCAM_SAETZE: &[&str] = &[
    "konto wurde gesperrt", "konto gesperrt", "verify your account", "bestätigen sie ihre identität", "sofort handeln",
    "innerhalb von 24 stunden", "free nitro", "gratis nitro", "free robux", "gratis robux", "steam gift", "sie haben gewonnen",
    "you have won", "gewinnspiel", "paket konnte nicht zugestellt", "zollgebühr", "seed phrase", "wallet verbinden",
    "connect wallet", "crack", "keygen", "free download full version", "dein pc ist infiziert", "your computer is infected",
    "rufen sie sofort", "call support now", "gift card", "geschenkkarte",
];

/// Registrierbarer Name, grob: vorletztes Label (bei co.uk, com.au usw. das davor).
fn haupt_name(host: &str) -> (&str, &str) {
    let labels: Vec<&str> = host.split('.').filter(|l| !l.is_empty()).collect();
    let n = labels.len();
    if n < 2 {
        return (host, "");
    }
    let tld = labels[n - 1];
    if n >= 3 && ["co", "com", "org", "net", "gov"].contains(&labels[n - 2]) && tld.len() == 2 {
        return (labels[n - 3], tld);
    }
    (labels[n - 2], tld)
}

/// Warnzeichen, die man schon an der Adresse sieht.
pub fn url_flags(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        out.push("Die Adresse ist kaputt oder ungewöhnlich geschrieben.".into());
        return out;
    };
    let host = url.host_str().unwrap_or("").to_lowercase();
    if url.scheme() == "http" {
        out.push("Keine verschlüsselte Verbindung (http statt https).".into());
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        out.push("Statt eines Namens steht eine nackte IP-Adresse da, das machen seriöse Seiten fast nie.".into());
    }
    if host.contains("xn--") {
        out.push("Die Adresse enthält getarnte Sonderzeichen (Punycode), typisch für nachgemachte Seiten.".into());
    }
    if !url.username().is_empty() {
        out.push("Ein @ in der Adresse versteckt, wohin der Link wirklich geht.".into());
    }
    let (name, tld) = haupt_name(&host);
    if TLD_RISKANT.contains(&tld) {
        out.push(format!("Die Endung .{tld} wird oft für Betrugsseiten benutzt."));
    }
    if host.split('.').count() > 4 || host.len() > 45 {
        out.push("Ungewöhnlich lange Adresse mit vielen Unterteilen.".into());
    }
    if host.matches('-').count() >= 3 {
        out.push("Viele Bindestriche im Namen, typisch für Fake-Seiten.".into());
    }
    let echt = MARKEN.iter().any(|m| name == *m) || EIGENE.contains(&name);
    if !echt {
        if let Some(m) = MARKEN.iter().filter(|m| m.len() >= 4).find(|m| host.contains(*m)) {
            out.push(format!("Die Seite tut so, als wäre sie {m}, gehört aber nicht {m} (eigentlich: {name}.{tld})."));
        }
    }
    if KURZLINKS.iter().any(|k| host == *k) {
        out.push("Ein Kurzlink, man sieht nicht, wohin er führt.".into());
    }
    let pfad = url.path().to_lowercase();
    if let Some(e) = PROGRAMM_ENDUNGEN.iter().find(|e| pfad.ends_with(*e)) {
        out.push(format!("Der Link lädt direkt eine Datei ({e}) herunter."));
    }
    out
}

/// Warnzeichen im Seiteninhalt.
pub fn page_flags(html: &str, https: bool) -> Vec<String> {
    let low = html.to_lowercase();
    let mut out = Vec::new();
    if !https && (low.contains("type=\"password\"") || low.contains("type='password'")) {
        out.push("Die Seite fragt nach einem Passwort, aber ohne Verschlüsselung.".into());
    }
    let treffer: Vec<&str> = SCAM_SAETZE.iter().copied().filter(|s| low.contains(s)).take(3).collect();
    if !treffer.is_empty() {
        out.push(format!("Typische Betrugs-Sätze auf der Seite: „{}“.", treffer.join("“, „")));
    }
    if low.matches("eval(").count() + low.matches("atob(").count() + low.matches("unescape(").count() >= 3 {
        out.push("Viel verschleierter Code auf der Seite.".into());
    }
    if low.contains("download") && PROGRAMM_ENDUNGEN[..9].iter().any(|e| low.contains(&format!("{e}\""))) {
        out.push("Die Seite bietet ein Programm zum Herunterladen an.".into());
    }
    out
}

fn urteil(flags: &[String]) -> &'static str {
    match flags.len() {
        0 => "Ich sehe keine Warnzeichen.",
        1 => "Leicht verdächtig.",
        2 => "Verdächtig, ich wäre vorsichtig.",
        _ => "Sehr verdächtig, das sieht nach Scam oder Schadsoftware aus.",
    }
}

#[cfg(windows)]
fn defender() -> Option<std::path::PathBuf> {
    // Neueste Plattform-Version zuerst, dann der klassische Ort.
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    let platform = std::path::Path::new(&pd).join(r"Microsoft\Windows Defender\Platform");
    let mut best: Option<std::path::PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(&platform) {
        let mut dirs: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.join("MpCmdRun.exe").is_file()).collect();
        dirs.sort();
        best = dirs.pop().map(|p| p.join("MpCmdRun.exe"));
    }
    best.or_else(|| {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        let p = std::path::Path::new(&pf).join(r"Windows Defender\MpCmdRun.exe");
        p.is_file().then_some(p)
    })
}

/// Lässt Windows Defender eine Datei oder einen Ordner prüfen. Gefundenes stellt Defender selbst unter Quarantäne.
#[cfg(windows)]
async fn defender_scan(path: &str) -> Result<String, ToolError> {
    let exe = defender().ok_or_else(|| {
        ToolError::new("Windows Defender ist nicht da oder ausgeschaltet (vielleicht läuft ein anderes Virenprogramm).")
    })?;
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(["-Scan", "-ScanType", "3", "-File", path]).creation_flags(0x0800_0000);
    let out = tokio::time::timeout(Duration::from_secs(30 * 60), cmd.output())
        .await
        .map_err(|_| ToolError::new("Der Scan hat über 30 Minuten gedauert, ich habe abgebrochen."))?
        .map_err(|e| ToolError::new(format!("Defender ließ sich nicht starten: {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    Ok(defender_result(out.status.code().unwrap_or(-1), &text))
}

#[cfg(not(windows))]
async fn defender_scan(_path: &str) -> Result<String, ToolError> {
    Err(ToolError::new("Der Virenscan geht nur am Windows-PC."))
}

/// Defender-Ausgabe kurz zusammenfassen (Exit 0 = sauber, 2 = etwas gefunden).
pub fn defender_result(code: i32, text: &str) -> String {
    let threats: Vec<String> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Threat")?.trim_start().strip_prefix(':').map(|r| r.trim().to_string()))
        .filter(|t| !t.is_empty())
        .take(5)
        .collect();
    match code {
        0 => "Windows Defender: nichts gefunden, sauber.".into(),
        2 => {
            let namen = if threats.is_empty() { String::new() } else { format!(" ({})", threats.join(", ")) };
            format!("Windows Defender hat Schadsoftware gefunden{namen}. Defender stellt sie unter Quarantäne. Nicht öffnen!")
        }
        _ => format!("Defender konnte nicht fertig prüfen (Code {code}). {}", text.lines().last().unwrap_or("").trim()),
    }
}

fn expand(path: &str) -> String {
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_default();
    let p = path.trim().trim_matches('"');
    match p.to_lowercase().as_str() {
        "downloads" | "download" => return format!("{home}\\Downloads"),
        "desktop" => return format!("{home}\\Desktop"),
        _ => {}
    }
    p.replace("%USERPROFILE%", &home).replace("~", &home)
}

impl VirenscanPlugin {
    async fn webseite(&self, url: &str) -> Result<String, ToolError> {
        let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
        let mut flags = url_flags(&url);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Nova-Sicherheitscheck")
            .build()
            .map_err(|e| ToolError::new(e.to_string()))?;
        let mut zusatz = String::new();
        match client.get(&url).send().await {
            Err(e) => zusatz = format!(" Die Seite selbst war nicht erreichbar ({e})."),
            Ok(resp) => {
                let ziel = resp.url().clone();
                if ziel.host_str() != reqwest::Url::parse(&url).ok().as_ref().and_then(|u| u.host_str()) {
                    zusatz.push_str(&format!(" Der Link leitet weiter nach {}.", ziel.host_str().unwrap_or("?")));
                    for f in url_flags(ziel.as_str()) {
                        if !flags.contains(&f) {
                            flags.push(f);
                        }
                    }
                }
                let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
                let dispo = resp.headers().get("content-disposition").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
                if dispo.contains("attachment") || ct.contains("octet-stream") || ct.contains("msdownload") || ct.contains("android.package") {
                    flags.push("Der Link startet sofort einen Download. Ich habe ihn nicht heruntergeladen.".into());
                } else if ct.contains("html") || ct.is_empty() {
                    let body = resp.bytes().await.map(|b| b[..b.len().min(1_500_000)].to_vec()).unwrap_or_default();
                    let html = String::from_utf8_lossy(&body).to_string();
                    flags.extend(page_flags(&html, ziel.scheme() == "https"));
                    #[cfg(windows)]
                    {
                        // Seiten-Text (nur Text, wird nicht ausgeführt) vom Defender prüfen lassen.
                        let dir = std::env::temp_dir().join("nova-scan");
                        let _ = std::fs::create_dir_all(&dir);
                        let f = dir.join("seite.html.txt");
                        if std::fs::write(&f, &body).is_ok() {
                            if let Ok(r) = defender_scan(&f.to_string_lossy()).await {
                                zusatz.push_str(&format!(" {r}"));
                            }
                            let _ = std::fs::remove_file(&f);
                        }
                    }
                }
            }
        }
        let mut s = format!("{}{}", urteil(&flags), zusatz);
        if !flags.is_empty() {
            s.push_str(&format!(" Gründe: {}", flags.join(" ")));
        }
        s.push_str(" (Hinweis: Das ist eine Prüfung auf Warnzeichen, keine Garantie. Bei Zweifel nichts eingeben und nichts herunterladen.)");
        Ok(s)
    }
}

#[async_trait::async_trait]
impl Plugin for VirenscanPlugin {
    fn name(&self) -> &str {
        "virenscan"
    }

    fn tools(&self) -> Vec<Value> {
        vec![
            tool(
                "virenscan",
                "Prüft eine Datei oder einen Ordner am PC mit Windows Defender auf Viren (kostenlos, dauert bei Ordnern \
                 etwas). Frag vorher, ob du scannen sollst. Gefundenes stellt Defender unter Quarantäne. \
                 Für 'Downloads' oder 'Desktop' reicht das Wort.",
                json!({"pfad": {"type": "string", "description": "Datei oder Ordner, z.B. C:\\Users\\...\\Downloads\\setup.exe oder 'Downloads'"}}),
                &["pfad"],
            ),
            tool(
                "webseite_pruefen",
                "Prüft eine Webseite oder einen Link auf Scam, Phishing, Fake-Shop und Virus-Downloads: Warnzeichen in \
                 der Adresse (nachgemachte Marken, komische Endungen, Weiterleitungen, direkte Downloads) und auf der \
                 Seite; unter Windows prüft Defender zusätzlich den Seiten-Text. Lädt keine Programme herunter.",
                json!({"url": {"type": "string", "description": "Die Adresse oder der Link"}}),
                &["url"],
            ),
        ]
    }

    fn handle(&self, _tool: &str, _args: &Value) -> Result<String, ToolError> {
        Err(ToolError::new("nur asynchron"))
    }

    async fn handle_async(&self, name: &str, args: &Value) -> Result<String, ToolError> {
        match name {
            "virenscan" => {
                let p = expand(arg_str(args, "pfad").ok_or_else(|| ToolError::new("Kein Pfad angegeben."))?);
                if !std::path::Path::new(&p).exists() {
                    return Err(ToolError::new(format!("{p} gibt es nicht.")));
                }
                defender_scan(&p).await
            }
            "webseite_pruefen" => {
                let u = arg_str(args, "url").ok_or_else(|| ToolError::new("Keine Adresse angegeben."))?;
                self.webseite(u).await
            }
            _ => Err(ToolError::new(format!("Unbekanntes Werkzeug: {name}"))),
        }
    }

    fn context(&self) -> String {
        "Virenschutz: Du kannst Dateien/Ordner mit virenscan (Windows Defender) und Links mit webseite_pruefen prüfen. \
         Biete es von dir aus an, wenn etwas verdächtig aussieht."
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_paypal_is_flagged_real_one_not() {
        let fake = url_flags("http://paypal-konto-sicherheit.xyz/login");
        assert!(fake.len() >= 3, "{fake:?}");
        assert!(fake.iter().any(|f| f.contains("paypal")));
        assert!(url_flags("https://www.paypal.com/de/signin").is_empty());
        assert!(url_flags("https://www.amazon.co.uk/").is_empty());
    }

    #[test]
    fn downloads_and_ip_links_are_flagged() {
        let f = url_flags("http://185.23.4.9/free-robux.exe");
        assert!(f.iter().any(|x| x.contains("IP-Adresse")));
        assert!(f.iter().any(|x| x.contains(".exe")));
        assert!(url_flags("https://xn--pypal-4ve.com").iter().any(|x| x.contains("Punycode")));
    }

    #[test]
    fn scam_page_text_is_flagged() {
        let f = page_flags("<h1>Free Nitro!</h1><p>Ihr Konto wurde gesperrt</p><input type=\"password\">", false);
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(page_flags("<p>Hallo</p>", true).is_empty());
    }

    #[test]
    fn defender_output_is_summarised() {
        assert!(defender_result(0, "Scan starting...\nScan finished.").contains("sauber"));
        let r = defender_result(2, "found 1 threats.\nThreat                  : Trojan:Win32/Wacatac.B!ml\n");
        assert!(r.contains("Wacatac") && r.contains("Quarantäne"), "{r}");
    }
}
