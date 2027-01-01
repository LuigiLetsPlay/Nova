package de.varo.nova

import android.content.Context
import org.json.JSONArray

/** Einstellungen der App. Die Schlüssel kommen beim Koppeln vom PC, man kann sie aber auch selbst eintragen. */
class Prefs(context: Context) {
    private val p = context.getSharedPreferences("nova", Context.MODE_PRIVATE)

    private fun str(key: String, def: String = "") = p.getString(key, def) ?: def
    private fun put(key: String, value: String) = p.edit().putString(key, value).apply()

    /** Schlüssel und Kopplungs-Token liegen verschlüsselt (Android-Keystore, Schlüssel verlässt das Handy nie). */
    private fun secret(key: String): String {
        val raw = str(key)
        if (raw.isEmpty()) return raw
        if (!raw.startsWith(SecretBox.PREFIX)) {
            // alter Klartext-Wert: gleich verschlüsselt neu ablegen
            putSecret(key, raw)
            return raw
        }
        return SecretBox.open(raw) ?: ""
    }
    private fun putSecret(key: String, value: String) = put(key, if (value.isEmpty()) "" else SecretBox.seal(value) ?: value)

    var userName: String
        get() = str("user_name", "Varo")
        set(v) = put("user_name", v)
    var anthropicKey: String
        get() = secret("anthropic_api_key")
        set(v) = putSecret("anthropic_api_key", v.trim())
    /** "abo" = bezahlte API nur nach seinem Ja (sonst freie KIs über den PC und sein Claude-Abo am PC), "api" = bezahlte API */
    var claudeZugang: String
        get() = str("claude_zugang", "abo")
        set(v) = put("claude_zugang", v)
    var model: String
        get() = str("model", "claude-opus-5-5")
        set(v) = put("model", v)
    var elevenKey: String
        get() = secret("elevenlabs_api_key")
        set(v) = putSecret("elevenlabs_api_key", v.trim())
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

    var snapWake: Boolean
        get() = p.getBoolean("snap_wake", true)
        set(v) = p.edit().putBoolean("snap_wake", v).apply()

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
        get() = secret("pc_token")
        set(v) = putSecret("pc_token", v)
    var pcMac: String
        get() = str("pc_mac")
        set(v) = put("pc_mac", v.trim())
    var pcBroadcast: String
        get() = str("pc_broadcast", "255.255.255.255")
        set(v) = put("pc_broadcast", v.trim())

    val paired get() = pcToken.isNotEmpty()

    /** Schlüssel der Brillen-App (aus dem Brillen-Link, oder automatisch vom PC): damit ist das Handy ihr Rückhalt */
    var brilleToken: String
        get() = secret("brille_token")
        set(v) = putSecret("brille_token", v.trim())

    /** Briefkasten-Server für die Fernverbindung (kommt vom PC) */
    var relayUrl: String
        get() = str("relay_url", "https://ntfy.sh")
        set(v) = put("relay_url", v.trim())

    /** Werkzeuge, die Handy und PC gemeinsam nutzen (Definitionen vom PC, JSON-Liste) */
    var sharedTools: String
        get() = str("shared_tools", "[]")
        set(v) = put("shared_tools", v)

    /** Was noch an den PC muss (Werkzeug-Aufrufe und Gesprächszeilen), JSON-Liste */
    var outbox: String
        get() = str("outbox", "[]")
        set(v) = put("outbox", v)

    /** Wann das Wissen vom PC zuletzt geholt wurde (ms) */
    var snapshotAt: Long
        get() = p.getLong("snapshot_at", 0)
        set(v) = p.edit().putLong("snapshot_at", v).apply()

    /** Kalender-Kopie vom PC (Text) */
    var pcCalendar: String
        get() = str("pc_calendar")
        set(v) = put("pc_calendar", v)

    /** "kostenlos" = Stimme und Spracherkennung des Handys, "elevenlabs" = ElevenLabs (kostet Credits) */
    /** Bis wann ElevenLabs pausiert (Credits leer oder Fehler), danach wieder versuchen. */
    var elevenPauseUntil: Long
        get() = p.getLong("eleven_pause", 0)
        set(v) = p.edit().putLong("eleven_pause", v).apply()

    /** Nova startet mit dem Handy (aus = nur, wenn du ihn in der App startest). */
    var autostart: Boolean
        get() = p.getBoolean("autostart", true)
        set(v) = p.edit().putBoolean("autostart", v).apply()

    var voiceEngine: String
        get() = str("voice_engine", "elevenlabs")
        set(v) = put("voice_engine", v)

    /** Name der gewählten Android-Stimme (leer = automatisch die beste deutsche) */
    var androidVoice: String
        get() = str("android_voice")
        set(v) = put("android_voice", v)

    /** Nur auf die eingelernte Stimme hören */
    var voiceLock: Boolean
        get() = p.getBoolean("voice_lock", false)
        set(v) = p.edit().putBoolean("voice_lock", v).apply()

    /** Deine Stimme und die Stimmen anderer Leute (Abdruck, Proben, Personen) */
    fun voices() = Voices({ str(it) }, { k, v -> put(k, v) })

    /** Kostenlose KI-Schlüssel (vom PC), damit Nova auch ohne PC denken kann */
    /** Google-Gemini-Stimme (kostenlos mit dem Google-Schlüssel), „aus“ = nicht benutzen */
    var googleStimme: String
        get() = str("google_stimme", "Charon")
        set(v) = put("google_stimme", v)
    /** Google-Stimme im Gratis-Limit: bis dann auslassen */
    var googlePauseUntil: Long
        get() = p.getLong("google_pause", 0L)
        set(v) = p.edit().putLong("google_pause", v).apply()
    var freiGoogle: String
        get() = secret("frei_google_key")
        set(v) = putSecret("frei_google_key", v.trim())
    var freiGroq: String
        get() = secret("frei_groq_key")
        set(v) = putSecret("frei_groq_key", v.trim())
    var freiOpenrouter: String
        get() = secret("frei_openrouter_key")
        set(v) = putSecret("frei_openrouter_key", v.trim())
    var azureKey: String
        get() = secret("azure_speech_key")
        set(v) = putSecret("azure_speech_key", v)
    var azureRegion: String
        get() = str("azure_speech_region", "westeurope")
        set(v) = put("azure_speech_region", v)

    /** Stimmprofil (Merkmale, JSON) */
    var voicePrint: String
        get() = str("voice_print")
        set(v) = put("voice_print", v)

    /** Auch bei ausgeschaltetem Bildschirm zuhören (kostet mehr Akku) */
    var listenScreenOff: Boolean
        get() = p.getBoolean("listen_screen_off", true)
        set(v) = p.edit().putBoolean("listen_screen_off", v).apply()

    /** Empfindlichkeit fürs Zuhören 1 (nur laut und nah) .. 5 (auch leise) */
    var sensitivity: Int
        get() = p.getInt("sensitivity", 3)
        set(v) = p.edit().putInt("sensitivity", v.coerceIn(1, 5)).apply()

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

/** AES-256-GCM mit einem Schlüssel im Android-Keystore (kann nicht ausgelesen oder kopiert werden). */
object SecretBox {
    const val PREFIX = "ks:"
    private const val ALIAS = "nova-geheimnisse"

    private fun key(): javax.crypto.SecretKey {
        val ks = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? javax.crypto.SecretKey)?.let { return it }
        val gen = javax.crypto.KeyGenerator.getInstance(android.security.keystore.KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            android.security.keystore.KeyGenParameterSpec.Builder(
                ALIAS,
                android.security.keystore.KeyProperties.PURPOSE_ENCRYPT or android.security.keystore.KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(android.security.keystore.KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(android.security.keystore.KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    fun seal(plain: String): String? = runCatching {
        val c = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
        c.init(javax.crypto.Cipher.ENCRYPT_MODE, key())
        PREFIX + android.util.Base64.encodeToString(c.iv + c.doFinal(plain.toByteArray()), android.util.Base64.NO_WRAP)
    }.getOrNull()

    fun open(stored: String): String? = runCatching {
        val raw = android.util.Base64.decode(stored.removePrefix(PREFIX), android.util.Base64.NO_WRAP)
        val c = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
        c.init(javax.crypto.Cipher.DECRYPT_MODE, key(), javax.crypto.spec.GCMParameterSpec(128, raw, 0, 12))
        String(c.doFinal(raw, 12, raw.size - 12))
    }.getOrNull()
}
