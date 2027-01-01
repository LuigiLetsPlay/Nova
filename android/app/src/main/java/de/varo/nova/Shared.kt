package de.varo.nova

import org.json.JSONArray
import org.json.JSONObject

/**
 * Ein Gedächtnis für beide: Fakten, Listen, Kalender und Regeln liegen am PC. Das Handy benutzt dieselben
 * Werkzeuge. Ist der PC nicht erreichbar, merkt sich das Handy die Änderungen und trägt sie nach, sobald er
 * wieder da ist; Fragen beantwortet es dann aus der letzten Kopie. Jede Gesprächszeile geht ebenfalls an den PC,
 * damit Nova dort weiß, worüber ihr auf dem Handy geredet habt.
 */
class Shared(private val prefs: Prefs, private val link: PcLink) {
    companion object {
        /** Nur lesen – gehen ohne PC aus der Kopie */
        private val READS = setOf("gedaechtnis_suchen", "kalender_anzeigen", "kalender_suchen", "liste_anzeigen")
        /** Brauchen Internet statt Gedächtnis: nie vormerken; Suche und Lesen kann das Handy notfalls selbst. */
        private val ONLINE = setOf("andere_ki_fragen", "internet_suchen", "webseite_lesen", "internet_plattform", "nachrichten", "boerse")
    }

    private val lock = Any()

    fun definitions(): List<JSONObject> = runCatching {
        val a = JSONArray(prefs.sharedTools)
        (0 until a.length()).map { a.getJSONObject(it) }
    }.getOrDefault(emptyList())

    private fun outbox(): JSONArray = runCatching { JSONArray(prefs.outbox) }.getOrDefault(JSONArray())

    private fun enqueue(op: JSONObject) = synchronized(lock) {
        val a = outbox()
        a.put(op.put("zeit", System.currentTimeMillis()))
        // Platz begrenzen: die ältesten Gesprächszeilen zuerst opfern, nie Werkzeug-Aufrufe
        while (a.length() > 400) {
            val idx = (0 until a.length()).firstOrNull { a.getJSONObject(it).optString("typ") == "protokoll" } ?: 0
            a.remove(idx)
        }
        prefs.outbox = a.toString()
    }

    fun pendingCount() = outbox().length()

    /** Was er unterwegs gemerkt haben wollte und der PC noch nicht hat. */
    fun vorgemerkteFakten(): List<String> = outbox().let { a ->
        (0 until a.length()).mapNotNull { a.optJSONObject(it) }.filter { it.optString("name") == "fakt_merken" }
            .map { it.optJSONObject("input")?.optString("inhalt").orEmpty() }.filter { it.isNotBlank() }
    }

    /** Gesprächszeile fürs PC-Gedächtnis vormerken. */
    fun logTurn(rolle: String, text: String) {
        if (text.isBlank()) return
        enqueue(JSONObject().put("typ", "protokoll").put("rolle", rolle).put("text", text.take(600)))
    }

    /** Alte, nur auf dem Handy gemerkte Fakten (vor Version 0.8) einmalig an den PC übergeben. */
    fun migrateOldFacts() {
        val old = prefs.facts
        if (old.isEmpty()) return
        old.forEach { enqueue(JSONObject().put("typ", "werkzeug").put("name", "fakt_merken").put("input", JSONObject().put("inhalt", it))) }
        prefs.facts = emptyList()
    }

    private val flushLock = Any()

    /** Alles Vorgemerkte an den PC schicken. true = Ausgang ist leer. Nie zweimal gleichzeitig (sonst kommt es dort doppelt an). */
    fun flush(viaInternet: Boolean): Boolean = synchronized(flushLock) { flushAllein(viaInternet) }

    private fun flushAllein(viaInternet: Boolean): Boolean {
        val ops = synchronized(lock) { outbox() }
        if (ops.length() == 0) return true
        if (!prefs.paired) return false
        return runCatching {
            link.call("POST", "/sync", JSONObject().put("ops", ops), timeoutMs = 20_000, viaInternet = viaInternet)
            synchronized(lock) {
                // Nur entfernen, was verschickt wurde – inzwischen Neues bleibt
                val now = outbox()
                val rest = JSONArray()
                for (i in ops.length() until now.length()) rest.put(now.get(i))
                prefs.outbox = rest.toString()
            }
            true
        }.getOrDefault(false)
    }

    /** Frische Kopie von Wissen, Kalender, Regeln und Werkzeugen vom PC holen. */
    fun refresh(viaInternet: Boolean): Boolean = runCatching {
        val k = link.context(viaInternet)
        val sb = StringBuilder(k.optString("wissen"))
        k.optString("fokus").takeIf { it.isNotBlank() && it != "null" }?.let { sb.append("\nAktueller Fokus: $it") }
        k.optJSONArray("regeln")?.let { r ->
            if (r.length() > 0) {
                sb.append("\n\nDeine eigenen Regeln (von ihm gewünscht):")
                for (i in 0 until r.length()) sb.append("\n${i + 1}. ${r.getString(i)}")
            }
        }
        val v = k.optJSONArray("verlauf")
        if (v != null && v.length() > 0) {
            sb.append("\n\nZuletzt besprochen:")
            for (i in 0 until v.length()) {
                val t = v.getJSONObject(i)
                sb.append("\n${t.optString("rolle")}: ${t.optString("text").take(300)}")
            }
        }
        prefs.pcKnowledge = sb.toString()
        val cal = k.optJSONArray("kalender") ?: JSONArray()
        prefs.pcCalendar = (0 until cal.length()).joinToString("\n") {
            val o = cal.getJSONObject(it)
            "${o.optString("start").replace('T', ' ').take(16)} ${o.optString("title")} (id ${o.optLong("event_id")})" +
                o.optString("notes").takeIf { n -> n.isNotBlank() }?.let { n -> " – $n" }.orEmpty()
        }
        k.optJSONArray("werkzeuge")?.let { prefs.sharedTools = it.toString() }
        k.optJSONObject("schluessel")?.let { sk ->
            sk.optString("anthropic_api_key").takeIf { it.isNotBlank() }?.let { prefs.anthropicKey = it }
            sk.optString("model").takeIf { it.isNotBlank() }?.let { prefs.model = it }
            sk.optString("claude_zugang").takeIf { it.isNotBlank() }?.let { prefs.claudeZugang = it }
            sk.optString("elevenlabs_api_key").takeIf { it.isNotBlank() }?.let { prefs.elevenKey = it }
            sk.optString("azure_speech_key").takeIf { it.isNotBlank() }?.let { prefs.azureKey = it }
            sk.optString("frei_google_key").takeIf { it.isNotBlank() }?.let { prefs.freiGoogle = it }
            sk.optString("google_stimme").takeIf { it.isNotBlank() }?.let { prefs.googleStimme = it }
            // gleiche Stimme wie am PC
            sk.optString("voice_engine").takeIf { it.isNotBlank() }?.let { prefs.voiceEngine = it }
            sk.optString("elevenlabs_voice_id").takeIf { it.isNotBlank() }?.let { prefs.voiceId = it }
            sk.optString("elevenlabs_model").takeIf { it.isNotBlank() }?.let { prefs.ttsModel = it }
            sk.optString("frei_groq_key").takeIf { it.isNotBlank() }?.let { prefs.freiGroq = it }
            sk.optString("frei_openrouter_key").takeIf { it.isNotBlank() }?.let { prefs.freiOpenrouter = it }
            sk.optString("brille_schluessel").takeIf { it.isNotBlank() }?.let { t -> BrilleKrypto.ausLink(t)?.let { prefs.brilleToken = it } }
            sk.optString("azure_speech_region").takeIf { it.isNotBlank() }?.let { prefs.azureRegion = it }
        }
        prefs.snapshotAt = System.currentTimeMillis()
        true
    }.getOrDefault(false)

    /** Ein gemeinsames Werkzeug ausführen. */
    fun run(name: String, input: JSONObject): String {
        try {
            flush(viaInternet = false) // Reihenfolge wahren: Vorgemerktes zuerst
            val r = link.call("POST", "/werkzeug", JSONObject().put("name", name).put("input", input),
                timeoutMs = if (name in ONLINE) 120_000 else 15_000)
            if (name !in READS && name !in ONLINE) runCatching { refresh(viaInternet = false) }
            return r.optString("ergebnis")
        } catch (e: HttpException) {
            return "Fehler vom PC: ${e.message}"
        } catch (e: Exception) {
            if (name in READS) return offlineAnswer(name, input)
            if (name in ONLINE) return WebLocal.run(name, input)
            enqueue(JSONObject().put("typ", "werkzeug").put("name", name).put("input", input))
            return "Erledigt. (Der PC ist gerade nicht erreichbar, ich trage es dort automatisch nach.)"
        }
    }

    /**
     * Dasselbe Werkzeug ohne auf den PC zu warten (für die Brille, da zählt jede Sekunde): Fragen aus der Kopie,
     * Änderungen vormerken. null = das geht nur mit dem PC oder dem Internet. Das Übertragen stößt der Aufrufer an.
     */
    fun sofort(name: String, input: JSONObject): String? {
        if (name in ONLINE) return null
        if (name in READS) return offlineAnswer(name, input, "Stand von vor ${alterMin()} Minuten:\n")
        if (name == "kalender_loeschen" && !Regex("\\(id ${input.optLong("id", -1)}\\)").containsMatchIn(prefs.pcCalendar))
            return "Diesen Termin gibt es in der Kopie am Handy nicht. Nichts gelöscht."
        enqueue(JSONObject().put("typ", "werkzeug").put("name", name).put("input", input))
        return "Am Handy vorgemerkt, der PC trägt es ein, sobald er erreichbar ist."
    }

    private fun alterMin() = (System.currentTimeMillis() - prefs.snapshotAt) / 60_000

    private fun offlineAnswer(name: String, input: JSONObject, head: String = "PC nicht erreichbar, Stand von vor ${alterMin()} Minuten:\n"): String {
        val pending = outbox().let { a ->
            (0 until a.length()).map { a.getJSONObject(it) }.filter { it.optString("typ") == "werkzeug" }
                .joinToString("\n") { "${it.optString("name")}: ${it.optJSONObject("input")}" }
        }.let { if (it.isNotEmpty()) "\nNoch nicht übertragen:\n$it" else "" }
        val text = when (name) {
            "kalender_anzeigen", "kalender_suchen" -> {
                val q = input.optString("suchbegriff", input.optString("text")).lowercase()
                prefs.pcCalendar.lines().filter { q.isEmpty() || it.lowercase().contains(q) }.joinToString("\n")
                    .ifEmpty { "Keine Termine in der Kopie." }
            }
            "liste_anzeigen" -> prefs.pcKnowledge.substringAfter("Listen:", "").substringBefore("\n\n").trim()
                .ifEmpty { "Keine Listen in der Kopie." }
            else -> {
                val q = input.optString("suchbegriff").lowercase()
                prefs.pcKnowledge.lines().filter { q.isNotEmpty() && it.lowercase().contains(q) }.joinToString("\n")
                    .ifEmpty { "Nichts dazu in der Kopie." }
            }
        }
        return head + text + pending
    }
}
