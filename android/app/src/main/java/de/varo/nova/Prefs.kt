package de.varo.nova

import android.content.Context
import org.json.JSONArray

/** Einstellungen der App. Die Schlüssel kommen beim Koppeln vom PC, man kann sie aber auch selbst eintragen. */
class Prefs(context: Context) {
    private val p = context.getSharedPreferences("nova", Context.MODE_PRIVATE)

    private fun str(key: String, def: String = "") = p.getString(key, def) ?: def
    private fun put(key: String, value: String) = p.edit().putString(key, value).apply()

    var userName: String
        get() = str("user_name", "Varo")
        set(v) = put("user_name", v)
    var anthropicKey: String
        get() = str("anthropic_api_key")
        set(v) = put("anthropic_api_key", v.trim())
    var model: String
        get() = str("model", "claude-opus-5-5")
        set(v) = put("model", v)
    var elevenKey: String
        get() = str("elevenlabs_api_key")
        set(v) = put("elevenlabs_api_key", v.trim())
    var voiceId: String
        get() = str("elevenlabs_voice_id", "pNInz6obpgDQGcFmaJgB")
        set(v) = put("elevenlabs_voice_id", v)
    var ttsModel: String
        get() = str("elevenlabs_model", "eleven_multilingual_v2")
        set(v) = put("elevenlabs_model", v)
    var sttModel: String
        get() = str("stt_model", "scribe_v1")
        set(v) = put("stt_model", v)
    var language: String
        get() = str("language", "de")
        set(v) = put("language", v)
    var wakeWord: String
        get() = str("wake_word", "nova")
        set(v) = put("wake_word", v)

    /** "immer" = hört dauerhaft aufs Weckwort, "tippen" = nur nach Tippen auf das Symbol */
    var listenMode: String
        get() = str("listen_mode", "immer")
        set(v) = put("listen_mode", v)

    // PC-Verbindung
    var pcHost: String
        get() = str("pc_host")
        set(v) = put("pc_host", v.trim())
    var pcName: String
        get() = str("pc_name", "PC")
        set(v) = put("pc_name", v)
    var pcToken: String
        get() = str("pc_token")
        set(v) = put("pc_token", v)
    var pcMac: String
        get() = str("pc_mac")
        set(v) = put("pc_mac", v.trim())
    var pcBroadcast: String
        get() = str("pc_broadcast", "255.255.255.255")
        set(v) = put("pc_broadcast", v.trim())

    val paired get() = pcHost.isNotEmpty() && pcToken.isNotEmpty()

    /** Lebt Nova gerade hier? */
    var living: Boolean
        get() = p.getBoolean("living", true)
        set(v) = p.edit().putBoolean("living", v).apply()

    /** Seit wann (ms) Nova hier lebt bzw. wann er zuletzt hier benutzt wurde – der neuere Ort gewinnt. */
    var since: Long
        get() = p.getLong("since", 0)
        set(v) = p.edit().putLong("since", v).apply()

    /** In welcher Ecke das Symbol sitzt: 0 oben links, 1 oben rechts, 2 unten links, 3 unten rechts */
    var corner: Int
        get() = p.getInt("corner", 1)
        set(v) = p.edit().putInt("corner", v).apply()

    /** Was Nova sich auf dem Handy gemerkt hat */
    var facts: List<String>
        get() = runCatching {
            val a = JSONArray(str("facts", "[]"))
            (0 until a.length()).map { a.getString(it) }
        }.getOrDefault(emptyList())
        set(v) = put("facts", JSONArray(v.takeLast(60)).toString())

    /** Wissen vom PC (wird bei jeder Übergabe aufgefrischt) */
    var pcKnowledge: String
        get() = str("pc_knowledge")
        set(v) = put("pc_knowledge", v)
}
