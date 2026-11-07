//! Erkennt das Weckwort ("Nova") am Anfang eines erkannten Satzes.

use unicode_normalization::UnicodeNormalization;

const VARIANTS: [&str; 7] = ["nova", "nowa", "novah", "nover", "noa", "noah", "novo"];

fn norm(word: &str) -> String {
    word.to_lowercase()
        .nfkd()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// "Nova, wie spät ist es?" -> Some("wie spät ist es?")
/// "Hey Nova" -> Some("")
/// "Ich mag Supernova" -> None
pub fn split_wake_word(text: &str, wake_word: &str) -> Option<String> {
    let wake = norm(wake_word);
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().take(3).enumerate() {
        let w = norm(word);
        if w == wake || VARIANTS.contains(&w.as_str()) {
            let rest = words[i + 1..].join(" ");
            return Some(
                rest.trim_start_matches([' ', ',', '.', '!', '?', ':', ';', '-'])
                    .to_string(),
            );
        }
    }
    // Name am Ende: „Mach mal das Licht aus, Nova.“ (aber nicht „Wir reden später über Nova“)
    if words.len() >= 2 {
        let last = norm(words[words.len() - 1]);
        let before = norm(words[words.len() - 2]);
        if (last == wake || VARIANTS.contains(&last.as_str())) && !NOT_VOCATIVE.contains(&before.as_str()) {
            let rest = words[..words.len() - 1].join(" ");
            return Some(rest.trim_end_matches([' ', ',', '.', '!', '?', ':', ';', '-']).to_string());
        }
    }
    None
}

/// Wörter, nach denen der Name keine Anrede ist („über Nova“, „frag Nova“).
const NOT_VOCATIVE: [&str; 19] = [
    "uber", "von", "mit", "die", "der", "den", "dem", "zu", "zur", "bei", "an", "fur", "frag", "sag", "meine", "mein",
    "deine", "dein", "ohne",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases() {
        let w = |t: &str| split_wake_word(t, "nova");
        assert_eq!(
            w("Nova, wie spät ist es?").as_deref(),
            Some("wie spät ist es?")
        );
        assert_eq!(
            w("nova mach Discord auf").as_deref(),
            Some("mach Discord auf")
        );
        assert_eq!(w("Hey Nova").as_deref(), Some(""));
        assert_eq!(
            w("Okay hey Nowa, trag was ein").as_deref(),
            Some("trag was ein")
        );
        assert_eq!(w("Ich mag Supernova"), None);
        assert_eq!(w("Wir reden später über Nova"), None);
        assert_eq!(w("Mach mal das Licht im Flur aus, Nova.").as_deref(), Some("Mach mal das Licht im Flur aus"));
        assert_eq!(w(""), None);
        assert_eq!(
            split_wake_word("Jarvis, Licht an", "jarvis").as_deref(),
            Some("Licht an")
        );
    }
}
