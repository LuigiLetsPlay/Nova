package de.varo.nova

import java.text.Normalizer

/** Weckwort und „Nova switch PC/Handy“ – erkannt ohne Claude, kostet nichts. (Wie am PC.) */
object Words {
    private val APPS = mapOf(
        "insta" to "instagram", "instagram" to "instagram", "whatsapp" to "whatsapp", "whats app" to "whatsapp",
        "tiktok" to "tiktok", "tik tok" to "tiktok", "youtube" to "youtube", "spotify" to "spotify",
        "snapchat" to "snapchat", "snap" to "snapchat", "telegram" to "telegram", "discord" to "discord",
        "chrome" to "chrome", "kamera" to "kamera", "galerie" to "galerie", "netflix" to "netflix",
        "twitch" to "twitch", "maps" to "maps", "google maps" to "maps", "chatgpt" to "chatgpt",
    )

    /** „Öffne Insta“, „Geh in mein WhatsApp“: Name der App, sonst null (dann denkt die KI). */
    fun openApp(text: String): String? {
        val l = text.lowercase().replace(Regex("[^\\p{L}\\p{N} ]"), " ").replace(Regex("\\s+"), " ").trim()
        val t = l.replace(Regex("^(?:(?:hey |ok |okay )?nova )+"), "").replace(Regex("^(?:öffne )+(?=öffne)"), "").replace(Regex("^öffne nova "), "")
        val m = Regex("^(?:bitte )?(?:kannst du (?:mir )?)?(?:öffne|öffnen|starte|start|mach|geh|gehe|geh mal|gehe mal|öffne mal|mach mal|zeig mir)" +
            "(?: mir| uns)?(?: mal)?(?: bitte)?(?: mal)?(?: in| auf)?(?: mein| meine| meinen| das| die| den)? (.+?)(?: auf| an| bitte| mal| auf| öffnen)*$").find(t)
            ?: Regex("^(?:kannst du |könntest du |würdest du )(?:mir |uns )?(?:bitte )?(?:mal )?(?:bitte )?(?:mein |meine |meinen |das |die |den )?(.+?) " +
                "(?:öffnen|starten|aufmachen)(?: bitte)?$").find(t) ?: return null
        if (Regex("\\b(pc|computer|rechner)\\b").containsMatchIn(l)) return null
        val name = m.groupValues[1].removeSuffix(" app").trim()
        if (name.split(" ").size > 3) return null
        return APPS[name] ?: name
    }

    /** Musik-Befehle, die sofort gehen (ohne KI) */
    sealed class Media {
        data class Play(val query: String?) : Media()
        data object Pause : Media()
        data object Next : Media()
        data object Prev : Media()
        data class Volume(val up: Boolean) : Media()
    }

    fun media(text: String): Media? {
        val t = text.lowercase().replace(Regex("[^\\p{L}\\p{N} ]"), " ").replace(Regex("\\s+"), " ").trim()
            .replace(Regex("^(?:(?:hey |ok |okay )?nova )+"), "").replace(Regex("^bitte "), "")
        if (Regex("^(nächstes|nächster|next) (lied|song|track)|^(lied|song) (überspringen|weiter)|^skip|^überspring").containsMatchIn(t)) return Media.Next
        if (Regex("^(vorheriges|letztes) (lied|song)|^(lied|song) zurück").containsMatchIn(t)) return Media.Prev
        if (Regex("^(musik |lied |song )?(pause|pausieren|stopp?)( die musik| das lied)?$|^(musik|lied) (aus|stopp?|anhalten)$|^(halt|mach) die musik (an|aus)$").containsMatchIn(t)) return Media.Pause
        if (Regex("^(mach )?(die musik |das )?lauter$").containsMatchIn(t)) return Media.Volume(true)
        if (Regex("^(mach )?(die musik |das )?leiser$").containsMatchIn(t)) return Media.Volume(false)
        if (Regex("^(musik an|mach musik an|spiel musik|spiele musik|musik bitte|weiter abspielen|musik weiter)$").containsMatchIn(t)) return Media.Play(null)
        val m = Regex("^(?:spiel|spiele|spiel mal|spiele mal|play|hör|lass) (?:mir |uns )?(?:mal )?(?:was von |etwas von |musik von |lieder von |den song |das lied |das album )?(.+?)(?: auf spotify| ab| an| laufen| bitte)*$").find(t) ?: return null
        val q = m.groupValues[1].trim()
        if (q.isEmpty() || Regex("^(ein lied|ein song|musik|was|etwas|irgendwas|was schönes|was gutes)( vor)?$").matches(q)) return Media.Play(null)
        if (q.split(" ").size > 6) return null
        return Media.Play(q)
    }

    /** Geht es um etwas am Handy (Apps, Nachrichten)? Das macht Nova am Handy selbst. */
    fun isPhoneTask(text: String): Boolean {
        val l = text.lowercase()
        if (Regex("\\b(pc|computer|rechner|laptop|claude|cloud|chatgpt|gpt|codex)\\b").containsMatchIn(l)) return false
        return listOf("whatsapp", "whats app", "insta", "tiktok", "snapchat", "telegram", "nachricht", "handy", "app ",
            "chat", "story", "wecker", "timer", "anruf", "ruf ", "sms", "youtube", "spotify", "kamera", "galerie", "foto")
            .any { it in "$l " }
    }

    /** „Nova, geh schlafen“ / „deaktivier dich“: am Handy Ruhe geben (Mikrofon aus), bis er Nova wieder holt. */
    fun isSleepCommand(text: String): Boolean {
        val l = text.lowercase().replace(Regex("[^\\p{L} ]"), " ").split(Regex("\\s+"))
            .filter { it.isNotEmpty() && norm(it) !in VARIANTS && it !in setOf("bitte", "mal", "jetzt", "hey", "okay", "ok") }
            .joinToString(" ")
        return Regex("^(geh schlafen|schlaf|schlafen|leg dich schlafen|deaktivier dich|deaktiviere dich|deaktivieren|" +
            "schalt dich aus|schalte dich aus|ausschalten|sei ruhig)$").matches(l)
    }

    /** Hat er „ja“ gesagt (z. B. zur Frage, ob die bezahlte API okay ist)? */
    fun isYes(text: String): Boolean {
        val l = text.lowercase().trim().trim { !it.isLetterOrDigit() }
        if (listOf("nein", "nicht", "lass").any { it in l }) return false
        return listOf("ja", "jo", "jap", "jep", "jawohl", "okay", "ok", "mach", "gerne", "klar", "nimm", "yes", "passt", "los")
            .any { l == it || l.startsWith("$it ") || l.startsWith("$it,") }
    }

    private val VARIANTS = setOf("nova", "nowa", "novah", "nover", "noa", "noah", "novo", "nofa", "nava")

    private fun norm(w: String) = Normalizer.normalize(w.lowercase(), Normalizer.Form.NFKD).filter { it.isLetterOrDigit() }

    /** "Nova, wie spät ist es?" -> "wie spät ist es?", "Hey Nova" -> "", "Supernova" -> null */
    fun splitWake(text: String, wake: String): String? {
        val words = text.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
        val w0 = norm(wake)
        for ((i, word) in words.take(3).withIndex()) {
            val w = norm(word)
            if (w == w0 || w in VARIANTS) {
                return words.drop(i + 1).joinToString(" ").trimStart(' ', ',', '.', '!', '?', ':', ';', '-')
            }
        }
        // Name am Ende: „Mach das Licht aus, Nova.“ (aber nicht „Wir reden über Nova“)
        if (words.size >= 2) {
            val last = norm(words.last())
            val before = norm(words[words.size - 2])
            if ((last == w0 || last in VARIANTS) && before !in NOT_VOCATIVE) {
                return words.dropLast(1).joinToString(" ").trimEnd(' ', ',', '.', '!', '?', ':', ';', '-')
            }
        }
        return null
    }

    private val NOT_VOCATIVE = setOf("uber", "von", "mit", "die", "der", "den", "dem", "zu", "zur", "bei", "an", "fur",
        "frag", "sag", "meine", "mein", "deine", "dein", "ohne")

    enum class Verdict { JA, NEIN, UNSICHER }

    private val ABOUT = setOf("ist", "war", "hat", "hatte", "kann", "konnte", "macht", "sagt", "sagte", "weiss", "findet",
        "wird", "soll", "muss", "mag", "versteht", "redet", "spricht", "antwortet", "und")
    private val GREET = setOf("hey", "hallo", "hi", "ok", "okay", "ja", "also", "jo", "na")
    private val YOU = setOf("du", "dir", "dich", "dein", "deine", "kannst", "bitte", "mach", "zeig", "sag", "schreib", "spiel")

    /** Redet er mit Nova? Schnelle Regel wie am PC; UNSICHER = den PC (freie KI) fragen. */
    fun addressed(text: String, wake: String, followup: Boolean): Verdict {
        val words = text.trim().split(Regex("\\s+")).map(::norm).filter { it.isNotEmpty() }
        if (words.isEmpty()) return Verdict.NEIN
        if (followup) return Verdict.UNSICHER
        if (splitWake(text, wake) == null) return Verdict.NEIN
        val w0 = norm(wake)
        val pos = words.indexOfFirst { it == w0 || it in VARIANTS }
        if (pos < 0) return Verdict.UNSICHER
        if (pos > 0 && pos == words.size - 1) return Verdict.JA // Name am Ende als Anrede
        if (pos > 0 && !words.take(pos).all { it in GREET }) return Verdict.UNSICHER
        val next = words.getOrNull(pos + 1) ?: return Verdict.JA
        return if (next in ABOUT) Verdict.UNSICHER else Verdict.JA
    }

    private val LAUTE = setOf("hm", "hmm", "okay", "ok", "aha", "achso", "lol", "haha", "mhm")

    /** Unsichere Sätze: nur als Antwort auf eine Frage von Nova zählen sie (sonst redet er wohl mit jemand anderem). */
    fun fallback(text: String, followup: Boolean, lastReply: String = ""): Boolean {
        if (!followup) return false
        val words = text.trim().split(Regex("\\s+")).map(::norm).filter { it.isNotEmpty() }
        return lastReply.trim().endsWith("?") && words.isNotEmpty() && !words.all { it in LAUTE }
    }

    enum class Target { PC, HANDY }

    private val SWITCH = setOf("switch", "switche", "switchen", "switsch", "swich", "swish", "switcher", "sweet", "wechsel",
        "wechsle", "wechseln", "geh", "gehe", "komm", "zieh", "spring", "rüber", "ruber", "zurück", "zuruck")
    private val FILLER = setOf("bitte", "mal", "den", "dem", "der", "die", "jetzt", "wieder", "ok", "okay", "hey",
        "du", "sollst", "kannst", "könntest", "solltest", "auf", "aufs", "mein", "meinem", "meinen", "mir", "zum", "zu",
        "ins", "in", "einfach", "doch", "schnell", "mich", "rein")
    private val MOVE = listOf("spring", "hüpf", "huepf", "zieh", "wander", "beam", "teleport", "gehst", "kommst")
    private val PC = setOf("pc", "pcs", "pece", "peace", "pize", "pizi", "computer", "rechner", "desktop", "laptop")
    private val PHONE = setOf("handy", "phone", "smartphone", "telefon", "hendy", "händy", "mobile")

    /** „Nova switch PC“, „switch zum PC“, „geh auf den Computer“, „Nova PC“ (auch wenn die Erkennung es leicht verhört) */
    fun switchCommand(text: String): Target? {
        val words = text.lowercase().split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }
            .filter { norm(it) !in VARIANTS && it !in FILLER }
        if (words.isEmpty() || words.size > 5) return null
        val target = when {
            words.any { it in PHONE } -> Target.HANDY
            words.any { it in PC } -> Target.PC
            else -> return null
        }
        // Ein Wort zum Wechseln, oder nur das Ziel allein („Nova, PC!“)
        return if (words.size == 1 || words.any { w -> w in SWITCH || w.startsWith("swit") || w.startsWith("wechs") ||
                MOVE.any { w.startsWith(it) } }) target else null
    }
}
