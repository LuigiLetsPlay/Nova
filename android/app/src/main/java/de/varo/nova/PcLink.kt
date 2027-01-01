package de.varo.nova

import android.content.Context
import android.net.ConnectivityManager
import org.json.JSONArray
import org.json.JSONObject
import java.net.ConnectException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket

/**
 * Verbindung zum PC: zuerst direkt im Heimnetz (Port 7341, schnell, kostet nichts), sonst über die
 * Fernverbindung (ntfy.sh, verschlüsselt, klappt überall). Wake-on-LAN geht nur im Heimnetz.
 * Alles blockierend – aus Dispatchers.IO aufrufen.
 */
class PcLink(private val context: Context, private val prefs: Prefs, private val relay: RelayClient? = null) {
    /** Was am PC gerade los ist */
    enum class Reach { NOVA, PC_AN_NOVA_AUS, NICHT_ERREICHBAR }

    companion object {
        const val PORT = 7341
        /** So lange gilt der PC nach einem Fehlschlag als aus (der Hintergrund-Check prüft regelmäßig nach) */
        const val DOWN_MS = 90_000L

        /** Broadcast-Adresse des WLANs, in dem das Handy gerade ist (z. B. 192.168.178.255). */
        fun wifiBroadcast(context: Context): String? = runCatching {
            val cm = context.getSystemService(ConnectivityManager::class.java)
            val lp = cm.getLinkProperties(cm.activeNetwork) ?: return null
            val la = lp.linkAddresses.firstOrNull { it.address is Inet4Address } ?: return null
            val ip = la.address.address.fold(0L) { acc, b -> (acc shl 8) or (b.toLong() and 0xFF) }
            val mask = if (la.prefixLength == 0) 0L else (0xFFFFFFFFL shl (32 - la.prefixLength)) and 0xFFFFFFFFL
            val b = (ip or (mask.inv() and 0xFFFFFFFFL))
            "${(b shr 24) and 255}.${(b shr 16) and 255}.${(b shr 8) and 255}.${b and 255}"
        }.getOrNull()

        /** Eigene IP-Adresse des Handys im WLAN (für die Fehlersuche). */
        fun ownIp(context: Context): String? = runCatching {
            val cm = context.getSystemService(ConnectivityManager::class.java)
            cm.getLinkProperties(cm.activeNetwork)?.linkAddresses?.firstOrNull { it.address is Inet4Address }?.address?.hostAddress
        }.getOrNull()

        /** Sucht Nova-PCs im WLAN per Rundruf. Gibt die IP-Adresse des ersten zurück, der antwortet. */
        fun discover(context: Context, timeoutMs: Int = 2500): Pair<String, String>? {
            DatagramSocket().use { s ->
                s.broadcast = true
                s.soTimeout = timeoutMs
                val msg = "NOVA_SUCHE".toByteArray()
                for (t in listOfNotNull(wifiBroadcast(context), "255.255.255.255").distinct()) {
                    runCatching { s.send(DatagramPacket(msg, msg.size, InetAddress.getByName(t), PORT)) }
                }
                val buf = ByteArray(512)
                val p = DatagramPacket(buf, buf.size)
                return runCatching {
                    s.receive(p)
                    val answer = JSONObject(String(p.data, 0, p.length))
                    p.address.hostAddress!! to answer.optString("pc", "PC")
                }.getOrNull()
            }
        }

        /** Schickt das „Aufwach-Paket“ (Magic Packet) an die Netzwerkkarte mit dieser MAC-Adresse. */
        fun wake(mac: String, broadcast: String, extra: List<String> = emptyList()) {
            val bytes = mac.split(':', '-').filter { it.isNotEmpty() }.map { it.toInt(16).toByte() }
            require(bytes.size == 6) { "Ungültige MAC-Adresse: $mac" }
            val packet = ByteArray(6 + 16 * 6)
            for (i in 0 until 6) packet[i] = 0xFF.toByte()
            for (i in 0 until 16) for (j in 0 until 6) packet[6 + i * 6 + j] = bytes[j]
            DatagramSocket().use { s ->
                s.broadcast = true
                val targets = linkedSetOf(broadcast.ifEmpty { "255.255.255.255" }, "255.255.255.255")
                targets.addAll(extra.filter { it.isNotEmpty() })
                repeat(3) {
                    for (t in targets) for (port in listOf(9, 7)) {
                        runCatching { s.send(DatagramPacket(packet, packet.size, InetAddress.getByName(t), port)) }
                    }
                }
            }
        }
    }

    /** Über welchen Weg die letzte Anfrage lief: "wlan" oder "internet" */
    @Volatile var lastRoute = ""
        private set

    private fun url(path: String) = "http://${prefs.pcHost}:$PORT$path"

    /** Im Heimnetz: Anfrage verschlüsselt verpacken (der Schlüssel selbst geht nie über die Leitung). */
    private fun lan(method: String, path: String, body: JSONObject?, timeoutMs: Int): JSONObject {
        if (prefs.pcHost.isEmpty()) throw ConnectException("keine PC-Adresse")
        val key = RelayCrypto.keys(prefs.pcToken).key
        val id = java.util.UUID.randomUUID().toString()
        val req = JSONObject().put("id", id).put("zeit", System.currentTimeMillis() / 1000)
            .put("method", method).put("path", path).put("body", body ?: JSONObject.NULL)
        val outer = try {
            // Im Heimnetz antwortet ein eingeschalteter PC sofort; ist er aus, nicht 8 Sekunden warten
            Http.json(url("/sicher"), "POST", body = JSONObject().put("zu", RelayCrypto.seal(key, req.toString().toByteArray())),
                timeoutMs = timeoutMs, connectMs = 2_500)
        } catch (e: HttpException) {
            if (e.status == 401) throw HttpException(401, "Nova am PC kennt dieses Handy nicht mehr. Bitte neu koppeln.")
            throw e
        }
        val plain = RelayCrypto.open(key, outer.optString("zu")) ?: throw HttpException(401, "Antwort vom PC nicht lesbar. Bitte neu koppeln.")
        val inner = JSONObject(String(plain))
        if (inner.optString("id") != id) throw HttpException(500, "Falsche Antwort vom PC")
        val status = inner.optInt("status", 500)
        val b = inner.optJSONObject("body") ?: JSONObject()
        if (status !in 200..299) throw HttpException(status, b.optString("fehler", "Fehler $status"))
        lastRoute = "wlan"
        return b
    }

    /**
     * Anfrage an Nova am PC. [viaInternet] = darf die Fernverbindung benutzen, wenn das Heimnetz nicht klappt
     * (sparsam einsetzen: ntfy.sh erlaubt nur begrenzt viele Nachrichten am Tag).
     */
    fun call(method: String, path: String, body: JSONObject? = null, timeoutMs: Int = 10_000, viaInternet: Boolean = true,
             force: Boolean = false): JSONObject {
        // PC war gerade eben nicht erreichbar (aus): sofort aufgeben statt bei jedem Schritt erneut lange zu warten.
        // Nur /status (force) prüft wirklich nach und hebt das wieder auf.
        if (!force && System.currentTimeMillis() < downUntil) throw ConnectException("PC ist gerade aus")
        try {
            return callOnce(method, path, body, timeoutMs, viaInternet).also { downUntil = 0L }
        } catch (e: HttpException) {
            downUntil = 0L // der PC hat geantwortet, nur mit einem Fehler
            throw e
        } catch (e: Exception) {
            // Nur wenn er wirklich nicht zu erreichen ist – eine langsame Antwort heißt nicht „aus“
            if (unreachable(e)) downUntil = System.currentTimeMillis() + DOWN_MS
            throw e
        }
    }

    private fun unreachable(e: Throwable): Boolean =
        e is ConnectException || e is java.net.NoRouteToHostException || e is java.net.UnknownHostException ||
            (e is java.net.SocketTimeoutException && e.message?.contains("connect", true) == true)

    /** Bis wann der PC als „aus“ gilt (nach einem Fehlschlag) */
    @Volatile var downUntil = 0L
    val pcSeemsOff get() = System.currentTimeMillis() < downUntil

    private fun callOnce(method: String, path: String, body: JSONObject?, timeoutMs: Int, viaInternet: Boolean): JSONObject {
        try {
            return lan(method, path, body, timeoutMs)
        } catch (e: HttpException) {
            throw e
        } catch (e: Exception) {
            // PC-Adresse geändert? Einmal im WLAN neu suchen.
            discover(context, 1200)?.let { (ip, _) ->
                if (ip != prefs.pcHost) {
                    prefs.pcHost = ip
                    runCatching { return lan(method, path, body, timeoutMs) }
                }
            }
            val r = relay
            if (!viaInternet || r == null || !r.connected) throw e
            return r.request(method, path, body, maxOf(timeoutMs, 15_000).toLong()).also { lastRoute = "internet" }
        }
    }

    /**
     * Ohne Code koppeln: Den PC im WLAN fragen; er klickt dort auf „Erlauben“ (oder sagt „ja“). Wartet bis zu zwei
     * Minuten. Sicher gegen Mithören und gegen jemanden, der sich dazwischenschaltet (genauso am PC, `link.rs`):
     * erst eine Zusage sha256(eigener Schlüssel), dann kommt der PC-Schlüssel, dann wird der eigene aufgedeckt.
     * Beide zeigen dieselbe Prüfzahl; er vergleicht sie. Die Schlüssel kommen nur verschlüsselt an dieses Handy.
     */
    fun pairAutomatically(host: String, status: (String) -> Unit) {
        val id = java.util.UUID.randomUUID().toString().replace("-", "")
        val device = "${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}".trim()
        val own = RelayCrypto.newKeyPair()
        val der = own.public.encoded
        val commit = RelayCrypto.b64(RelayCrypto.sha256(der))
        val start = System.currentTimeMillis()
        var pcPub: String? = null
        var shown = false
        while (System.currentTimeMillis() - start < 125_000) {
            val body = JSONObject().put("id", id).put("geraet", device).put("zusage", commit)
            if (pcPub != null) body.put("pub", RelayCrypto.b64(der))
            val r = Http.json("http://$host:$PORT/koppeln-anfrage", "POST", body = body, timeoutMs = 8000)
            when (r.optString("status")) {
                "ok" -> {
                    val pc = pcPub ?: throw HttpException(500, "Antwort vom PC nicht lesbar")
                    val key = RelayCrypto.pairingKey(RelayCrypto.sharedSecret(own, RelayCrypto.unb64(pc)), "ohne-code")
                    val plain = RelayCrypto.open(key, r.optString("zu")) ?: throw HttpException(500, "Antwort vom PC nicht lesbar")
                    return applyPairing(host, JSONObject(String(plain)))
                }
                "abgelehnt" -> throw HttpException(403, "Am PC abgelehnt.")
                "abgelaufen" -> throw HttpException(408, "Am PC kam keine Antwort. Nochmal versuchen.")
                else -> {
                    val got = r.optString("pub")
                    if (got.isNotEmpty()) {
                        // Der PC darf seinen Schlüssel nicht mittendrin wechseln (sonst schaltet sich jemand dazwischen)
                        if (pcPub != null && pcPub != got) throw HttpException(409, "Unterwegs hat sich etwas verändert. Bitte nochmal koppeln.")
                        if (pcPub == null) { pcPub = got; continue }
                    }
                    if (!shown && pcPub != null) {
                        shown = true
                        val zahl = RelayCrypto.pruefzahl(der, RelayCrypto.unb64(pcPub!!))
                        status("Prüfzahl: $zahl\n\nAm PC muss dieselbe Zahl stehen. Nur dann dort auf „Erlauben“ klicken. Steht da eine andere Zahl: ablehnen – dann versucht sich jemand dazwischenzuschalten.")
                    }
                }
            }
            Thread.sleep(2000)
        }
        throw HttpException(408, "Am PC kam keine Antwort. Nochmal versuchen.")
    }

    /** Koppeln mit dem Code vom PC (nur im Heimnetz). Übernimmt Schlüssel und Einstellungen. */
    fun pair(host: String, code: String) {
        // Schlüsseltausch: Schlüssel und Einstellungen kommen verschlüsselt, auch wenn jemand im WLAN mithört.
        val own = RelayCrypto.newKeyPair()
        val outer = Http.json(
            "http://$host:$PORT/koppeln", "POST",
            body = JSONObject().put("code", code.trim()).put("pub", RelayCrypto.b64(own.public.encoded)), timeoutMs = 8000,
        )
        val key = RelayCrypto.pairingKey(RelayCrypto.sharedSecret(own, RelayCrypto.unb64(outer.getString("pub"))), code.trim())
        val r = JSONObject(String(RelayCrypto.open(key, outer.getString("zu")) ?: throw HttpException(500, "Antwort vom PC nicht lesbar")))
        applyPairing(host, r)
    }

    /** Übernimmt Schlüssel und Einstellungen aus der (entschlüsselten) Kopplungs-Antwort. */
    private fun applyPairing(host: String, r: JSONObject) {
        prefs.pcHost = host
        prefs.pcToken = r.getString("token")
        prefs.pcName = r.optString("pc", "PC")
        prefs.userName = r.optString("name", prefs.userName)
        r.optString("anthropic_api_key").takeIf { it.isNotEmpty() }?.let { prefs.anthropicKey = it }
        r.optString("model").takeIf { it.isNotEmpty() }?.let { prefs.model = it }
        r.optString("claude_zugang").takeIf { it.isNotEmpty() }?.let { prefs.claudeZugang = it }
        r.optString("frei_google_key").takeIf { it.isNotEmpty() }?.let { prefs.freiGoogle = it }
        r.optString("google_stimme").takeIf { it.isNotEmpty() }?.let { prefs.googleStimme = it }
        r.optString("frei_groq_key").takeIf { it.isNotEmpty() }?.let { prefs.freiGroq = it }
        r.optString("frei_openrouter_key").takeIf { it.isNotEmpty() }?.let { prefs.freiOpenrouter = it }
        r.optString("elevenlabs_api_key").takeIf { it.isNotEmpty() }?.let { prefs.elevenKey = it }
        r.optString("elevenlabs_voice_id").takeIf { it.isNotEmpty() }?.let { prefs.voiceId = it }
        r.optString("elevenlabs_model").takeIf { it.isNotEmpty() }?.let { prefs.ttsModel = it }
        r.optString("voice_engine").takeIf { it.isNotEmpty() }?.let { prefs.voiceEngine = it }
        r.optString("stt_model").takeIf { it.isNotEmpty() }?.let { prefs.sttModel = it }
        r.optString("language").takeIf { it.isNotEmpty() }?.let { prefs.language = it }
        r.optString("wake_word").takeIf { it.isNotEmpty() }?.let { prefs.wakeWord = it }
        if (r.has("snap_wake")) prefs.snapWake = r.optBoolean("snap_wake", true)
        applyCommon(r)
    }

    private fun applyCommon(r: JSONObject) {
        r.optString("mac").takeIf { it.isNotEmpty() }?.let { prefs.pcMac = it }
        r.optString("broadcast").takeIf { it.isNotEmpty() }?.let { prefs.pcBroadcast = it }
        if (r.has("relay_url")) prefs.relayUrl = r.optString("relay_url")
    }

    /** PC einschalten: Aufwach-Paket an alle sinnvollen Adressen. */
    fun wakePc() = wake(prefs.pcMac, prefs.pcBroadcast, listOfNotNull(wifiBroadcast(context), prefs.pcHost))

    /**
     * Unterscheidet „PC aus“ von „PC an, aber Nova läuft dort nicht“: Ein eingeschalteter Windows-PC lehnt eine
     * Verbindung auf einen Port ohne Programm sofort ab, ein ausgeschalteter antwortet gar nicht.
     */
    fun probe(): Reach {
        if (prefs.pcHost.isEmpty()) return Reach.NICHT_ERREICHBAR
        return try {
            Socket().use { it.connect(InetSocketAddress(prefs.pcHost, PORT), 2500) }
            Reach.NOVA
        } catch (e: ConnectException) {
            if (e.message?.contains("ECONNREFUSED") == true || e.message?.contains("refused", true) == true) Reach.PC_AN_NOVA_AUS
            else Reach.NICHT_ERREICHBAR
        } catch (e: Exception) {
            Reach.NICHT_ERREICHBAR
        }
    }

    /** [jobs]: Aufträge, die Nova am PC fürs Handy hat (Handy-Steuerung), je {id, text, senden}. */
    data class Status(val ort: String, val since: Long, val notices: List<String>, val jobs: List<JSONObject> = emptyList())

    /** Wo lebt Nova laut PC? null = PC nicht erreichbar. */
    fun status(viaInternet: Boolean = false): Status? = runCatching {
        val r = call("GET", "/status", timeoutMs = 3000, viaInternet = viaInternet, force = true)
        applyCommon(r)
        val n = r.optJSONArray("nachrichten") ?: JSONArray()
        val j = r.optJSONArray("handy_auftraege") ?: JSONArray()
        Status(r.optString("ort", "pc"), r.optLong("seit", 0), (0 until n.length()).map { n.getString(it) },
            (0 until j.length()).mapNotNull { j.optJSONObject(it) })
    }.getOrNull()

    fun switchTo(ort: String): String =
        call("POST", "/wechsel", JSONObject().put("ort", ort)).optString("antwort")

    /** Dem PC melden: Nova ist jetzt wirklich hier (Symbol sichtbar). Sonst holt der PC ihn nach einer Minute zurück. */
    fun arrived() {
        runCatching { call("POST", "/angekommen", JSONObject().put("lebt", true), timeoutMs = 4000) }
    }

    /** Den PC fragen, ob der Satz an Nova gerichtet ist. null = PC nicht erreichbar. */
    fun addressed(text: String, followup: Boolean, lastReply: String): Boolean? = runCatching {
        call("POST", "/angesprochen", JSONObject().put("text", text).put("folgesatz", followup).put("zuletzt", lastReply.take(300)),
            timeoutMs = 7000, viaInternet = false).getBoolean("ja")
    }.getOrNull()

    /** Den PC einen Satz verstehen lassen (er hat ElevenLabs, Azure, freie KI und Whisper). null = PC nicht erreichbar. */
    fun transcribe(wav: ByteArray): Pair<String, String> = try {
        val r = call("POST", "/verstehen", JSONObject().put("wav", android.util.Base64.encodeToString(wav, android.util.Base64.NO_WRAP)),
            timeoutMs = 25_000, viaInternet = false)
        r.optString("text").trim() to r.optString("fehler")
    } catch (e: HttpException) {
        "" to (if (e.status == 404) "Nova am PC ist zu alt (bitte PC-Version 0.14.1 oder neuer)" else "Fehler ${e.status}")
    } catch (e: Exception) {
        "" to "nicht erreichbar (PC aus oder nicht im selben WLAN)"
    }

    fun context(viaInternet: Boolean = true): JSONObject = call("GET", "/kontext", timeoutMs = 8000, viaInternet = viaInternet)

    /** Auftrag an Nova am PC (dort mit allen PC-Werkzeugen). */
    /** Freie KIs des PCs (FreeLLMAPI) im Claude-Format, damit das Handy nicht die bezahlte API braucht. */
    fun ki(body: JSONObject, viaInternet: Boolean = true): JSONObject = call("POST", "/ki", body, timeoutMs = 40_000, viaInternet = viaInternet)

    fun task(text: String): String =
        call("POST", "/auftrag", JSONObject().put("text", text), timeoutMs = 180_000).optString("antwort")

    // ---------------------------------------------------------------- Handy-Steuerung

    /** Neue Nachrichten am Handy an Nova am PC melden (er sagt sie dort an). true = der PC hat sie. */
    fun reportMessages(items: List<Messages.Incoming>, viaInternet: Boolean): Boolean = runCatching {
        val a = JSONArray()
        items.forEach { a.put(JSONObject().put("app", it.app).put("von", it.from).put("text", it.text.take(500)).put("zeit", it.time)) }
        call("POST", "/meldung", JSONObject().put("nachrichten", a), timeoutMs = 5000, viaInternet = viaInternet).optBoolean("ok")
    }.getOrDefault(false)

    /** Ergebnis eines Handy-Auftrags zurück an den PC. */
    fun jobDone(id: String, answer: String) {
        runCatching { call("POST", "/handy-ergebnis", JSONObject().put("id", id).put("antwort", answer), timeoutMs = 8000) }
    }
}
