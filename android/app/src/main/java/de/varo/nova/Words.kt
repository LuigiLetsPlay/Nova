package de.varo.nova

import java.text.Normalizer

/** Weckwort und „Nova switch PC/Handy“ – erkannt ohne Claude, kostet nichts. (Wie am PC.) */
object Words {
    private val VARIANTS = setOf("nova", "nowa", "novah", "nover", "noa")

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
        return null
    }

    enum class Target { PC, HANDY }

    fun switchCommand(text: String): Target? {
        val words = text.lowercase().split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }
        if (words.isEmpty() || words.size > 6) return null
        val verb = words.any { it in setOf("switch", "switche", "wechsel", "wechsle", "wechseln", "geh", "komm") }
        if (!verb) return null
        return when {
            words.any { it in setOf("handy", "phone", "smartphone", "telefon") } -> Target.HANDY
            words.any { it in setOf("pc", "computer", "rechner", "desktop") } -> Target.PC
            else -> null
        }
    }
}
