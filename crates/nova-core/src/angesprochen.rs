//! Redet er gerade mit Nova oder mit jemand anderem? Erst eine schnelle Regel, und nur wenn die unsicher ist,
//! fragt Nova kurz eine schnelle freie KI (über FreeLLMAPI). Ohne freie KIs entscheidet allein die Regel.

use crate::settings::Settings;
use crate::tools::ki;
use crate::wakeword::split_wake_word;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Ja,
    Nein,
    Unsicher,
}

fn norm(w: &str) -> String {
    w.to_lowercase().nfkd().filter(|c| c.is_alphanumeric()).collect()
}

/// Wörter, die nach dem Namen eher „über Nova reden“ bedeuten („Nova ist echt gut“).
const ABOUT: [&str; 20] = [
    "ist", "war", "hat", "hatte", "kann", "konnte", "macht", "sagt", "sagte", "weiss", "findet", "wird", "soll",
    "muss", "mag", "versteht", "redet", "spricht", "antwortet", "und",
];
/// Wörter vor dem Namen, die eine Anrede sind („Hey Nova“, „Okay Nova“).
const GREET: [&str; 9] = ["hey", "hallo", "hi", "ok", "okay", "ja", "also", "jo", "na"];
/// Wörter, mit denen man jemanden direkt anspricht oder um etwas bittet.
const YOU: [&str; 12] = ["du", "dir", "dich", "dein", "deine", "kannst", "bitte", "mach", "zeig", "sag", "schreib", "spiel"];

/// „Nein Nova, du bist nicht gemeint“, „ich rede nicht mit dir“: Er sagt ausdrücklich, dass Nova still sein soll –
/// dann zählt auch der Name nicht als Anrede.
pub fn nicht_gemeint(text: &str) -> bool {
    let t: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { ' ' }).collect();
    let t = format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "));
    [
        " du bist nicht gemeint", " du bist doch nicht gemeint", " du bist gar nicht gemeint", " bist du nicht gemeint",
        " rede nicht mit dir", " red nicht mit dir", " rede doch nicht mit dir", " spreche nicht mit dir", " sprech nicht mit dir",
        " dich mein ich nicht", " dich meine ich nicht", " ich mein nicht dich", " ich meine nicht dich", " nova nicht du ",
    ]
    .iter()
    .any(|m| t.contains(m))
}

/// Schnelle Regel. `followup`: Satz ohne Weckwort direkt nach Novas Antwort.
pub fn quick(text: &str, wake_word: &str, followup: bool) -> Verdict {
    let words: Vec<String> = text.split_whitespace().map(norm).filter(|w| !w.is_empty()).collect();
    if words.is_empty() || nicht_gemeint(text) {
        return Verdict::Nein;
    }
    if followup {
        // Ohne Weckwort ist das nie sicher genug für ein Ja: die KI (oder die Ersatzregel) entscheidet
        return Verdict::Unsicher;
    }
    if split_wake_word(text, wake_word).is_none() {
        return Verdict::Nein;
    }
    let pos = words.iter().position(|w| crate::wakeword::ist_name(w, wake_word));
    let Some(pos) = pos else { return Verdict::Unsicher };
    if pos + 1 == words.len() && pos > 0 {
        return Verdict::Ja; // Name am Ende als Anrede: „… aus, Nova“
    }
    if pos > 0 && !words[..pos].iter().all(|w| GREET.contains(&w.as_str())) {
        return Verdict::Unsicher; // „Frag mal Nova …“, „Die Nova …“
    }
    match words.get(pos + 1) {
        None => Verdict::Ja, // nur „Nova“
        Some(next) if ABOUT.contains(&next.as_str()) => Verdict::Unsicher,
        Some(_) => Verdict::Ja,
    }
}

fn prompt(text: &str, wake_word: &str, followup: bool, last_reply: &str) -> String {
    let mut p = format!(
        "Ein Mikrofon neben einem Sprachassistenten namens „{wake_word}“ hat diesen Satz gehört:\n\"{text}\"\n"
    );
    if followup && !last_reply.is_empty() {
        let short: String = last_reply.chars().take(300).collect();
        p.push_str(&format!(
            "Der Assistent hat direkt davor gesagt: \"{short}\". Der Satz kam ohne seinen Namen.\n"
        ));
    }
    p.push_str(
        "Ist der Satz an den Assistenten gerichtet (eine Frage, Bitte oder ein Befehl an ihn, eine Antwort auf \
         seine Frage, oder das Gespräch mit ihm geht weiter)? Oder redet die Person erkennbar mit einem anderen \
         Menschen, telefoniert, kommentiert nur für sich (\"okay\", \"danke\", \"lol\") oder spricht über den Assistenten? ",
    );
    // Hat der Assistent gerade etwas gefragt, ist die Antwort meist für ihn; sonst ist ein Satz ohne Namen
    // oft schon für jemand anderen: dann lieber still sein als reinreden.
    if !followup || last_reply.trim_end().ends_with('?') {
        p.push_str("Im Zweifel JA. Antworte nur mit JA oder NEIN.");
    } else {
        p.push_str("Der Assistent hat nichts gefragt: im Zweifel NEIN. Antworte nur mit JA oder NEIN.");
    }
    p
}

/// Liest JA/NEIN aus der Antwort der KI.
pub fn parse_answer(a: &str) -> Option<bool> {
    let w = norm(a.split_whitespace().next().unwrap_or(""));
    match w.as_str() {
        "ja" | "yes" => Some(true),
        "nein" | "no" => Some(false),
        _ => None,
    }
}

/// Eigener kleiner HTTP-Zugang mit kurzer Wartezeit (die Prüfung darf das Zuhören nicht aufhalten).
pub fn client() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder().timeout(std::time::Duration::from_secs(6)).build().unwrap_or_default()
    })
}

/// Was soll Nova mit dem gehörten Satz tun? Some(Befehl) = an Nova gerichtet (leer = nur „Nova“ gerufen),
/// None = nicht für Nova.
pub async fn hear(s: &Settings, text: &str, followup: bool, last_reply: &str) -> Option<String> {
    let command = if followup { text.trim().to_string() } else { split_wake_word(text, &s.wake_word)? };
    if !followup && command.is_empty() {
        return Some(command);
    }
    check(client(), s, text, followup, last_reply).await.then_some(command)
}

/// Endgültige Entscheidung: an Nova gerichtet?
pub async fn check(client: &reqwest::Client, s: &Settings, text: &str, followup: bool, last_reply: &str) -> bool {
    let rule = quick(text, &s.wake_word, followup);
    match rule {
        Verdict::Ja => return true,
        Verdict::Nein => return false,
        Verdict::Unsicher => {}
    }
    if s.freellm_on() {
        let p = prompt(text, &s.wake_word, followup, last_reply);
        let first = ki::ask(client, s, "auto:fast", "", &p).await;
        // Kennt FreeLLMAPI das Profil nicht, entscheidet der Router selbst
        let result = match first {
            Err(e) if e.0.contains("Fehler 4") => ki::ask(client, s, "auto", "", &p).await,
            r => r,
        };
        if let Ok((answer, _)) = result {
            if let Some(yes) = parse_answer(&answer) {
                return yes;
            }
        }
    }
    // Ohne Urteil der KI: lieber reagieren. Er hat gerade mit Nova geredet, also geht das Gespräch meist weiter.
    // Nur sehr kurze Füllsätze („ja“, „okay“, „hm“) ohne Anrede nicht als neuen Auftrag nehmen.
    if followup {
        let words: Vec<String> = text.split_whitespace().map(norm).filter(|w| !w.is_empty()).collect();
        let asked = last_reply.trim_end().ends_with('?');
        let filler = words.iter().all(|w| ["hm", "hmm", "okay", "ok", "aha", "achso", "lol", "haha", "mhm"].contains(&w.as_str()));
        words.iter().any(|w| YOU.contains(&w.as_str())) || (asked && !filler) || text.trim().ends_with('?')
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert_eq!(quick("Nova, wie spät ist es?", "nova", false), Verdict::Ja);
        assert_eq!(quick("Hey Nova mach das Licht aus", "nova", false), Verdict::Ja);
        assert_eq!(quick("Nova", "nova", false), Verdict::Ja);
        assert_eq!(quick("Nova ist echt cool, oder?", "nova", false), Verdict::Unsicher);
        assert_eq!(quick("Frag mal Nova danach", "nova", false), Verdict::Unsicher);
        assert_eq!(quick("Mach das Licht aus, Nova", "nova", false), Verdict::Ja);
        assert_eq!(quick("Was machst du heute Abend?", "nova", false), Verdict::Nein);
        assert_eq!(quick("Und morgen?", "nova", true), Verdict::Unsicher);
        assert_eq!(quick("", "nova", true), Verdict::Nein);
        assert_eq!(quick("Nein, Nova, du bist nicht gemeint.", "nova", false), Verdict::Nein);
        assert_eq!(quick("Nova, ich rede nicht mit dir", "nova", true), Verdict::Nein);
        assert_eq!(parse_answer("JA."), Some(true));
        assert_eq!(parse_answer("Nein"), Some(false));
        assert_eq!(parse_answer("vielleicht"), None);
        assert!(prompt("Und morgen?", "nova", true, "Heute regnet es.").contains("Heute regnet es."));
    }

    #[tokio::test]
    async fn without_free_ai_rules_decide() {
        let s = Settings::default();
        let c = reqwest::Client::new();
        assert!(check(&c, &s, "Nova ist cool", false, "").await, "mit Weckwort lieber reagieren");
        assert!(!check(&c, &s, "Ja okay", true, "").await, "Füllsatz ist kein Auftrag");
        assert!(check(&c, &s, "Und wie wird es morgen?", true, "").await, "Gespräch geht weiter");
        assert!(check(&c, &s, "Kannst du das lauter machen?", true, "").await);
        assert!(!check(&c, &s, "Hast du Hunger?", false, "").await, "ohne Weckwort und kein Folgesatz");
        assert_eq!(hear(&s, "Nova, mach Musik an", false, "").await.as_deref(), Some("mach Musik an"));
        assert_eq!(hear(&s, "Hey Nova", false, "").await.as_deref(), Some(""));
        assert_eq!(hear(&s, "Komm mal runter", false, "").await, None);
        assert_eq!(hear(&s, "Hm okay", true, "Soll ich?").await, None);
        assert_eq!(hear(&s, "Ja", true, "Soll ich?").await.as_deref(), Some("Ja"), "Antwort auf seine Frage");
        assert_eq!(hear(&s, "Ich geh gleich noch einkaufen", true, "Erledigt.").await, None, "redet mit jemand anderem");
    }
}
