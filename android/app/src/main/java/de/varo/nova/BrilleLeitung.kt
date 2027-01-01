package de.varo.nova

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

/** Pfade und Schlüssel der Leitung zwischen Brille und Handy (genauso in `brille-web/krypto.js`, `handySchluessel`). */
object BrilleKrypto {
    class Keys(val frageTopic: String, val antwortTopic: String, val key: ByteArray)

    private fun sha(s: String) = MessageDigest.getInstance("SHA-256").digest(s.toByteArray())
    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    /** Eigene Namen und ein eigener Schlüssel: Was für den PC bestimmt ist, kann am Handy niemand nochmal einwerfen. */
    fun keys(token: String) = Keys(
        "novah" + hex(sha("nova-brille-handy:$token")).take(24),
        "novah" + hex(sha("nova-brille-handy-antwort:$token")).take(24),
        sha("nova-brille-handy-key:$token"),
    )

    /** Der Schlüssel aus dem Brillen-Link („…/#k=…“) oder der Schlüssel allein; null = nichts Passendes dabei. */
    fun ausLink(text: String): String? {
        val t = text.trim()
        val k = Regex("[#&]k=([0-9a-fA-F]{32,128})(?![0-9a-zA-Z])").find(t)?.groupValues?.get(1) ?: t
        return k.takeIf { Regex("[0-9a-fA-F]{32,128}").matches(it) }
    }
}

/**
 * Die Leitung von der Brille zum Handy in der Tasche, dasselbe „Rohr“ wie zum PC (`brille-web/leitung.js`,
 * `relay.rs`): Das Handy holt mit GET ab, die Brille schickt mit POST, Antworten gehen auf den Pfad der offenen
 * Brillen-App („von“). Der Dienst speichert nichts und sieht nur Verschlüsseltes.
 */
class BrilleLeitung(
    token: String,
    private val base: String,
    private val scope: CoroutineScope,
    private val jetzt: () -> Long = System::currentTimeMillis,
    private val log: (String) -> Unit = {},
    /** Bearbeitet eine Nachricht der Brille. null = keine Antwort nötig. */
    private val bearbeite: suspend (JSONObject) -> JSONObject?,
) {
    companion object {
        const val ROHR = "https://ppng.io"
        private const val MAX_ALTER_S = 300L
        /** So lange nach dem letzten Lebenszeichen gilt die App auf der Brille als offen (sie meldet sich alle 40 s). */
        const val OFFEN_MS = 100_000L
        /** Darauf wartet die Brille länger: bestätigen, dass der Auftrag angekommen ist, wenn er nicht gleich fertig ist.
         *  Eine Bestätigung belegt die Leitung und hält die Antwort auf, deshalb nicht bei jedem Auftrag. */
        private const val BESTAETIGEN_MS = 900L
        private val LANG = setOf("frage", "senden", "werkzeug")
        private val TEXT = "text/plain".toMediaType()
    }

    private val keys = BrilleKrypto.keys(token)

    // Ist Nova auf der Brille offen, kurze Lebenszeichen (ein Abriss fällt schnell auf), sonst selten (spart Akku)
    private val flott = OkHttpClient.Builder().connectTimeout(10, TimeUnit.SECONDS).readTimeout(0, TimeUnit.MILLISECONDS)
        .writeTimeout(30, TimeUnit.SECONDS).pingInterval(25, TimeUnit.SECONDS).build()
    private val sparsam = flott.newBuilder().connectionPool(okhttp3.ConnectionPool()).pingInterval(4, TimeUnit.MINUTES).build()

    @Volatile private var abholen: Call? = null
    @Volatile private var abholenFlott = false
    @Volatile var kunde = ""
        private set
    @Volatile private var zuletzt = 0L
    private var jobs = listOf<Job>()
    private val gesehen = LinkedHashMap<String, Long>()
    private val reihen = ConcurrentHashMap<String, Mutex>()

    /** Ist Nova gerade auf der Brille offen? */
    fun offen() = kunde.isNotEmpty() && jetzt() - zuletzt < OFFEN_MS

    fun start() {
        if (jobs.isNotEmpty()) return
        jobs = listOf(
            scope.launch(Dispatchers.IO) { empfangen() },
            scope.launch {
                while (isActive) {
                    delay(30_000)
                    if (!offen() && abholenFlott) neu()
                }
            },
        )
    }

    fun stop() {
        jobs.forEach { it.cancel() }
        jobs = emptyList()
        abholen?.cancel()
    }

    /** Neu verbinden (anderes Netz, oder die Brille ist weg und die sparsame Leitung reicht). */
    fun neu() { abholen?.cancel() }

    private suspend fun empfangen() {
        var pause = 500L
        while (kotlinx.coroutines.currentCoroutineContext().isActive) {
            val beginn = jetzt()
            val schnell = offen()
            val call = (if (schnell) flott else sparsam).newCall(Request.Builder().url("$base/${keys.frageTopic}").build())
            abholenFlott = schnell
            abholen = call
            try {
                val (status, text) = call.execute().use { it.code to (it.body?.string() ?: "") }
                if (status == 200) {
                    pause = 500
                    if (text.isNotBlank()) scope.launch(Dispatchers.IO) { runCatching { eingang(text) }.onFailure { log("Brille: ${it.message}") } }
                    continue
                }
                // 400: Der Dienst glaubt, hier warte noch unsere alte Anfrage. Andere Fehler: langsamer werden.
                delay(if (status == 400) 400 else pause)
                if (status != 400) pause = minOf(pause * 2, 30_000)
            } catch (_: java.io.IOException) {
                // Nach langem Warten getrennt (oder selbst abgebrochen): gleich neu. Sofort gescheitert: kein Netz, langsamer.
                if (jetzt() - beginn > 15_000) { pause = 500; delay(300) } else { delay(pause); pause = minOf(pause * 2, 30_000) }
            }
        }
    }

    private fun erstesMal(id: String): Boolean = synchronized(gesehen) {
        val alt = gesehen.put(id, jetzt())
        while (gesehen.size > 500) gesehen.remove(gesehen.keys.first())
        alt == null
    }

    private suspend fun eingang(sealed: String) {
        val req = RelayCrypto.open(keys.key, sealed)?.let { runCatching { JSONObject(String(it)) }.getOrNull() } ?: return
        val id = req.optString("id").take(64)
        val von = req.optString("von").filter { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' }.take(32)
        if (id.isEmpty() || von.isEmpty() || Math.abs(jetzt() / 1000 - req.optLong("zeit")) > MAX_ALTER_S) return
        val art = req.optString("art")
        if (!erstesMal(id)) {
            // Die Brille schickt einmal nach, wenn die Bestätigung ausblieb: nochmal bestätigen, nie doppelt ausführen
            if (art in LANG) sende(von, JSONObject().put("typ", "angekommen").put("id", id))
            return
        }
        // Nova ist auf der Brille zu (oder im Hintergrund): Neues sagt das Handy wieder selbst an
        if (art == "weg") { if (kunde == von) zuletzt = 0; return }
        kunde = von
        zuletzt = jetzt()
        val bestaetigung = if (art in LANG) scope.launch { delay(BESTAETIGEN_MS); sende(von, JSONObject().put("typ", "angekommen").put("id", id)) } else null
        val antwort = try { bearbeite(req) } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            JSONObject().put("typ", "fehler").put("fehler", "Am Handy ging das schief: ${e.message}")
        } finally { bestaetigung?.cancel() } ?: return
        antwort.put("id", id)
        // Zog die App inzwischen auf einen neuen Pfad um, dorthin
        if (!sende(von, antwort) && kunde != von) sende(kunde, antwort)
    }

    /** Von selbst etwas melden. false = Nova ist auf der Brille nicht offen oder hat nicht abgeholt. */
    suspend fun melde(m: JSONObject): Boolean = offen() && sende(kunde, m)

    /** Fertig ist es erst, wenn die Brille es abgeholt hat. */
    private suspend fun sende(von: String, m: JSONObject): Boolean = reihen.getOrPut(von) { Mutex() }.withLock {
        if (reihen.size > 32) reihen.keys.filter { it != von && it != kunde }.forEach { reihen.remove(it) }
        val inhalt = RelayCrypto.seal(keys.key, m.toString().toByteArray())
        val beginn = jetzt()
        withContext(Dispatchers.IO) {
            while (jetzt() - beginn < 8_000) {
                val call = flott.newCall(Request.Builder().url("$base/${keys.antwortTopic}$von").post(inhalt.toRequestBody(TEXT)).build())
                var zeilen = 0
                // Der Dienst meldet zeilenweise: erst „wartet auf den Empfänger“, und sobald die Brille abholt, geht es weiter
                val wache = scope.launch { delay(8_000); if (zeilen < 2) call.cancel(); delay(12_000 + inhalt.length / 15L); call.cancel() }
                try {
                    val status = call.execute().use { r ->
                        if (r.code != 200) return@use r.code
                        val q = r.body!!.source()
                        while (true) {
                            val z = q.readUtf8Line() ?: break
                            if (z.contains("[ERROR]")) return@use 0
                            if (z.isNotBlank()) zeilen++
                        }
                        200
                    }
                    if (status == 200) return@withContext true
                    if (status != 400) return@withContext false
                } catch (_: java.io.IOException) {
                    return@withContext false
                } finally { wache.cancel() }
                delay(250)
            }
            false
        }
    }
}
