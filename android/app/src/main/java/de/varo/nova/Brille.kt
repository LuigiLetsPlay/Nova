package de.varo.nova

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.PowerManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Nachrichten und Wissen so zurechtlegen, wie die Brille sie anzeigt (ohne Android, deshalb testbar). */
object BrilleAnsicht {
    private const val CHATS = 6
    private const val JE_CHAT = 8

    /** Chats, der neueste zuerst; darin die Nachrichten von alt nach neu. [app] leer = alle Apps. */
    fun chats(alle: List<Messages.Incoming>, app: String, von: String = ""): List<List<Messages.Incoming>> {
        val a = app.lowercase().trim()
        val v = von.lowercase().trim()
        return alle.filter { (a.isEmpty() || it.app.lowercase().contains(a)) && (v.isEmpty() || passt(it, v)) }
            .groupBy { it.app to it.chat }.values
            .sortedByDescending { c -> c.maxOf { it.time } }
            .take(CHATS)
            .map { c -> c.sortedBy { it.time }.takeLast(JE_CHAT) }
    }

    private fun passt(m: Messages.Incoming, name: String) = m.chat.lowercase().contains(name) || m.sender.lowercase().contains(name)

    fun alsJson(chats: List<List<Messages.Incoming>>): JSONArray {
        val uhr = SimpleDateFormat("HH:mm", Locale.GERMAN)
        return JSONArray(chats.map { c ->
            JSONObject().put("app", c[0].app).put("server", c[0].chat).put("name", c[0].app).put("gruppe", c.any { it.group })
                .put("nachrichten", JSONArray(c.map {
                    JSONObject().put("wer", it.sender.take(60)).put("zeit", uhr.format(Date(it.time))).put("text", it.text.take(600))
                }))
        })
    }

    /** An wen eine Antwort ginge: genau ein Chat, sonst der Grund, warum nicht. */
    fun empfaenger(
        alle: List<Messages.Incoming>, an: String, app: String, beantwortbar: (Messages.Incoming) -> Boolean = { it.reply != null },
    ): Pair<Messages.Incoming?, String> {
        val name = an.lowercase().trim()
        if (name.isEmpty()) return null to "Es fehlt, an wen."
        val treffer = chats(alle.filter(beantwortbar), app, name).map { it.last() }
        val genau = treffer.filter { it.chat.lowercase() == name }
        val wahl = genau.ifEmpty { treffer }
        return when (wahl.size) {
            0 -> null to "Von „$an“ ist am Handy gerade keine Nachricht da, auf die ich antworten kann. Neue Chats anfangen geht von der Brille aus nicht."
            1 -> wahl[0] to ""
            else -> null to "Das passt auf mehrere: ${wahl.joinToString(", ") { "${it.chat} (${it.app})" }}. Frag ihn, welchen er meint."
        }
    }

    /** Eine Meldung für die Brille. Den Inhalt sagt sie nicht an, nur wer wo geschrieben hat. */
    fun meldung(neu: List<Messages.Incoming>): JSONObject {
        val m = neu.maxBy { it.time }
        val nurEiner = neu.all { it.chat == m.chat && it.app == m.app }
        val text = when {
            nurEiner && m.group -> "In der Gruppe ${m.chat} auf ${m.app} gibt es ${if (neu.size == 1) "eine neue Nachricht" else "${neu.size} neue Nachrichten"}."
            nurEiner -> "${m.sender} hat dir auf ${m.app} geschrieben."
            else -> Messages.announcement(neu)
        }
        return JSONObject().put("typ", "meldung").put("quelle", "handy").put("app", m.app).put("wer", m.sender.take(60)).put("chat", m.chat.take(80))
            .put("gruppe", nurEiner && m.group).put("mehrere", !nurEiner).put("zahl", neu.size).put("text", text.take(300))
    }

    /** Einzelne Fakten aus dem Wissen vom PC (Zeilen „- (12) Trinkt gern Eistee“), die neuesten zuletzt. */
    fun fakten(wissen: String, vorgemerkt: List<String>): List<String> =
        (wissen.lineSequence().map { it.trim() }.filter { it.startsWith("- (") }
            .map { it.replace(Regex("^- \\(\\d+\\)\\s*"), "") }.toList() + vorgemerkt)
            .filter { it.isNotBlank() }.map { it.take(300) }.takeLast(60)

    /** Werkzeuge, die Google auf der Brille direkt am Handy auslösen darf: nichts verschicken, kein Bildschirm, kein PC. */
    val KURZ = setOf("fakt_merken", "liste_hinzufuegen", "liste_entfernen", "liste_anzeigen", "kalender_eintragen", "kalender_anzeigen",
        "wecker_stellen", "timer_stellen", "app_oeffnen")

    /** Was „musik“ heißt: play (mit oder ohne Titel), pause, weiter, zurueck, lauter, leiser. */
    fun musik(was: String, titel: String): Words.Media? = when (was.lowercase().trim()) {
        "play", "spielen", "an" -> Words.Media.Play(titel.trim().take(120).ifEmpty { null })
        "pause", "stopp", "aus" -> Words.Media.Pause
        "weiter", "naechstes", "nächstes" -> Words.Media.Next
        "zurueck", "zurück", "vorheriges" -> Words.Media.Prev
        "lauter" -> Words.Media.Volume(true)
        "leiser" -> Words.Media.Volume(false)
        else -> null
    }

    val MUSIK_DEF: JSONObject get() = JSONObject().put("name", "musik").put("description", "Musik am Handy, sofort: abspielen, anhalten, nächstes oder voriges Lied, lauter, leiser. Die Antwort sagt, was wirklich läuft: Gib genau das weiter und behaupte nie, ein Lied läuft, wenn es dort nicht steht.")
        .put("input_schema", JSONObject().put("type", "object").put("required", JSONArray(listOf("was"))).put("properties", JSONObject()
            .put("was", JSONObject().put("type", "string").put("enum", JSONArray(listOf("play", "pause", "weiter", "zurueck", "lauter", "leiser"))))
            .put("titel", JSONObject().put("type", "string").put("description", "Nur bei play: Lied, Künstler oder Playlist; weglassen = weiterspielen"))))
}

/**
 * Das Handy in der Tasche als Rückhalt für Nova auf der Brille: Gedächtnis, Nachrichten (WhatsApp, Discord, …),
 * Kalender, Listen, Musik und Apps laufen hier, der PC darf aus sein. Läuft im [NovaService] mit, auch wenn Nova
 * gerade am PC wohnt.
 */
class Brille(
    private val context: Context,
    private val prefs: Prefs,
    private val shared: Shared,
    private val link: PcLink,
    private val scope: CoroutineScope,
    private val werkzeuge: () -> List<Tool>,
    private val musik: (Words.Media) -> Unit,
) {
    private companion object {
        /** Bildschirm bedienen und verschicken geht von der Brille aus nicht über die KI (Handy steckt in der Tasche) */
        val GESPERRT = setOf("bildschirm_lesen", "bildschirm_ansehen", "tippen", "tippen_bei", "eingeben", "wischen", "handy_taste",
            "kalender_oeffnen", "nachricht_senden", "schnellantwort", "whatsapp_schreiben", "nachrichten_lesen", "zum_pc_wechseln", "einstellung_aendern")
    }

    // Auch Novas Gehirn am Handy wartet bei Gedächtnis, Listen und Kalender nicht auf den PC
    private val brain = Brain(prefs) {
        val gemeinsam = shared.definitions().map { it.optString("name") }.toSet()
        werkzeuge().filter { it.name !in GESPERRT }.map { t ->
            if (t.name !in gemeinsam) t
            else Tool(t.name, t.description, t.params, t.required, raw = t.raw) { a -> shared.sofort(t.name, a)?.also { abgleich() } ?: t.run(a) }
        }
    }
    @Volatile private var geschoben = ""
    @Volatile private var letzterAbgleich = 0L
    private val reihe = Mutex()
    private var leitung: BrilleLeitung? = null
    private var token = ""
    private var netz: Network? = null
    private val netzWaechter = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            val anders = netz != null && netz != network
            netz = network
            if (anders) leitung?.neu() // WLAN ↔ Mobilfunk: die alte Verbindung ist tot
        }
    }
    private var horcht = false

    val offen get() = leitung?.offen() == true

    /** Startet die Leitung, sobald der Brillen-Schlüssel da ist (oder neu, wenn er sich geändert hat). */
    @Synchronized fun start() {
        val t = prefs.brilleToken
        if (t == token) return
        leitung?.stop()
        token = t
        leitung = if (t.isEmpty()) null else BrilleLeitung(t, BrilleLeitung.ROHR, scope, log = { NovaService.log(it) }, bearbeite = ::bearbeite).also { it.start() }
        if (t.isNotEmpty()) NovaService.log("Bereit für die Brille")
        if (!horcht && t.isNotEmpty()) horcht = runCatching { context.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(netzWaechter) }.isSuccess
    }

    @Synchronized fun stop() {
        leitung?.stop()
        leitung = null
        token = ""
        if (horcht) runCatching { context.getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(netzWaechter) }
        horcht = false
    }

    /** Neue Nachrichten auf der Brille melden. true = dort angekommen. */
    suspend fun melde(neu: List<Messages.Incoming>): Boolean = leitung?.melde(BrilleAnsicht.meldung(neu)) == true

    /** Die neuesten Chats schon vorher auf die Brille legen: „Wer hat geschrieben?“ zeigt sie dann ohne Nachfrage beim Handy. */
    fun schieben() {
        if (!offen || !Messages.isEnabled(context)) return
        val kanaele = BrilleAnsicht.alsJson(BrilleAnsicht.chats(Messages.list(), ""))
        val stand = "${leitung?.kunde}|$kanaele"
        if (stand == geschoben) return
        geschoben = stand
        scope.launch { if (leitung?.melde(JSONObject().put("typ", "chats").put("schub", true).put("kanaele", kanaele)) != true) geschoben = "" }
    }

    /** Vorgemerktes im Hintergrund an den PC geben und die Kopie auffrischen. Er wartet darauf nicht. */
    private fun abgleich() {
        letzterAbgleich = System.currentTimeMillis()
        scope.launch(Dispatchers.IO) { if (shared.flush(viaInternet = true)) shared.refresh(viaInternet = true) }
    }

    private suspend fun bearbeite(req: JSONObject): JSONObject? {
        // Im Tiefschlaf würde das Handy mitten in der Antwort einnicken
        val wach = context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nova:brille")
        wach.acquire(180_000)
        try {
            return when (req.optString("art")) {
                "hallo" -> JSONObject().also {
                    // Nova geht auf: Nachrichten schon mal hinlegen und die Kopie vom PC auffrischen, falls er läuft
                    scope.launch { kotlinx.coroutines.delay(300); schieben() }
                    val jetzt = System.currentTimeMillis()
                    if (jetzt - prefs.snapshotAt > 10 * 60_000 && jetzt - letzterAbgleich > 5 * 60_000) abgleich()
                }.put("typ", "da").put("geraet", "handy").put("direkt", prefs.freiGoogle.isNotBlank())
                    .put("nachrichten", Messages.isEnabled(context))
                "direkt" -> direkt()
                "nachrichten" -> nachrichten(req.optString("app"), req.optString("wer"))
                "empfaenger" -> {
                    val (m, grund) = BrilleAnsicht.empfaenger(Messages.list(), req.optString("an"), req.optString("app"))
                    if (m == null) fehler(grund) else JSONObject().put("typ", "empfaenger").put("ziel", ziel(m)).put("chat", m.chat).put("app", m.app)
                }
                "senden" -> senden(req.optString("ziel"), req.optString("text").trim())
                "merken" -> {
                    req.optString("du").trim().takeIf { it.isNotEmpty() }?.let { shared.logTurn(prefs.userName, it) }
                    req.optString("nova").trim().takeIf { it.isNotEmpty() }?.let { shared.logTurn("nova", it) }
                    null
                }
                "gesehen" -> {
                    BrilleAnsicht.chats(Messages.list(), req.optString("app"), req.optString("wer")).flatten().forEach { it.known = true; it.announced = true }
                    null
                }
                "tempo" -> { NovaService.log("Brille: ${req.optString("text").take(200)}"); null }
                "werkzeug" -> JSONObject().put("typ", "antwort").put("antwort", kurz(req.optString("name"), req.optJSONObject("input") ?: JSONObject()))
                "frage" -> JSONObject().put("typ", "antwort").put("antwort", auftrag(req.optString("text").trim()))
                else -> fehler("Das kann die Nova-App am Handy noch nicht. Gibt es ein Update?")
            }
        } finally { runCatching { if (wach.isHeld) wach.release() } }
    }

    private fun fehler(text: String) = JSONObject().put("typ", "fehler").put("fehler", text)

    /** Was die Brille braucht, um selbst mit Google zu sprechen: sein Schlüssel, Novas Stimme, das Gedächtnis. */
    private fun direkt(): JSONObject {
        val o = JSONObject().put("typ", "direkt")
        if (prefs.freiGoogle.isBlank()) return o.put("aus", true)
        return o.put("key", prefs.freiGoogle).put("name", prefs.userName).put("stimme", prefs.googleStimme.takeIf { it != "aus" } ?: "")
            .put("fakten", JSONArray(BrilleAnsicht.fakten(prefs.pcKnowledge, shared.vorgemerkteFakten())))
            .put("stand", if (prefs.snapshotAt > 0) SimpleDateFormat("dd.MM., HH:mm", Locale.GERMAN).format(Date(prefs.snapshotAt)) else "")
            .put("werkzeuge", JSONArray(werkzeuge().filter { it.name in BrilleAnsicht.KURZ }.map { it.definition() } + BrilleAnsicht.MUSIK_DEF))
            .put("termine", JSONArray(prefs.pcCalendar.lines().filter { it.isNotBlank() }.take(20).map { it.replace(Regex(" \\(id \\d+\\)"), "").take(200) }))
    }

    private fun nachrichten(app: String, von: String): JSONObject {
        if (!Messages.isEnabled(context)) return fehler("Nova darf am Handy deine Benachrichtigungen noch nicht lesen. In der Nova-App unter „Nachrichten & Handy steuern“ erlauben.")
        val chats = BrilleAnsicht.chats(Messages.list(), app, von)
        // Jetzt sieht er sie: nicht nochmal ansagen
        chats.flatten().forEach { it.known = true; it.announced = true }
        return JSONObject().put("typ", "chats").put("kanaele", BrilleAnsicht.alsJson(chats))
    }

    private fun ziel(m: Messages.Incoming) = "${m.key}|${m.chat}"

    /** Er hat Empfänger und Text auf der Brille gesehen und bestätigt (das prüft die Brillen-Seite an seinen eigenen Worten). */
    private fun senden(ziel: String, text: String): JSONObject {
        if (text.isEmpty()) return fehler("Der Text ist leer.")
        val m = Messages.list().firstOrNull { it.reply != null && ziel(it) == ziel } ?: return fehler("Diese Nachricht ist am Handy nicht mehr da, ich kann nicht mehr darauf antworten.")
        val r = Messages.quickReply(context, m, text.take(2000))
        NovaService.log("Brille: Antwort an ${m.chat} (${m.app}): ${r.take(40)}")
        return if (r.startsWith("Gesendet")) JSONObject().put("typ", "antwort").put("antwort", r) else fehler(r)
    }

    /** Ein einzelnes Werkzeug, von Google auf der Brille ausgewählt: kein zweites Modell dazwischen. */
    private suspend fun kurz(name: String, a: JSONObject): String {
        val t0 = System.currentTimeMillis()
        val r = when {
            name == "musik" -> when (val m = BrilleAnsicht.musik(a.optString("was"), a.optString("titel"))) {
                null -> "Das kann die Musik-Steuerung nicht."
                is Words.Media.Play -> Launcher.play(context, m.query)
                else -> { val vorher = Launcher.laeuft(context); musik(m); Launcher.nachsehen(context, vorher, m) }
            }
            // Ohne Eintrag hieße das: die ganze Liste löschen. Das nie auf Zuruf.
            name == "liste_entfernen" && a.optString("eintrag").isBlank() -> "Es fehlt, welcher Eintrag. Frag ihn."
            name !in BrilleAnsicht.KURZ -> "Dieses Werkzeug gibt es auf der Brille nicht."
            else -> {
                val t = werkzeuge().firstOrNull { it.name == name } ?: return "Dieses Werkzeug fehlt am Handy."
                if (t.raw != null) shared.sofort(name, a)?.also { abgleich() } ?: t.run(a) else t.run(a)
            }
        }
        NovaService.log("Brille: $name in ${System.currentTimeMillis() - t0} ms")
        return r
    }

    /** Ein Auftrag in seinen Worten: Musik und Apps sofort, sonst Novas Gehirn am Handy, der PC nur, wenn es dort passieren muss. */
    private suspend fun auftrag(text: String): String {
        if (text.isEmpty()) return "Ich habe keinen Auftrag bekommen."
        NovaService.log("Brille: „${text.take(80)}“")
        Words.media(text)?.let { m ->
            if (m is Words.Media.Play) return Launcher.play(context, m.query)
            val vorher = Launcher.laeuft(context)
            musik(m)
            return Launcher.nachsehen(context, vorher, m)
        }
        Words.openApp(text)?.takeIf { Launcher.find(context, it) != null }?.let { return Launcher.open(context, it) }
        return reihe.withLock {
            // Mit eigenen freien Schlüsseln direkt fragen, der Umweg über den PC kostet nur Zeit
            brain.free = if (FreeDirect.available(prefs) || !prefs.paired) null else { body -> link.ki(body, viaInternet = true) }
            var r = withTimeoutOrNull(100_000) { withContext(Dispatchers.IO) { brain.askBrille(text) } } ?: return@withLock "Das hat am Handy zu lange gedauert."
            if (r == Brain.TO_PC || r == Brain.KEY_PROBLEM) {
                r = if (!prefs.paired) "Am Handy komme ich gerade an keine KI."
                else withContext(Dispatchers.IO) { runCatching { link.task(text) }.getOrNull() }?.takeIf { it.isNotBlank() }
                    ?: "Das hat am Handy gerade nicht geklappt, und der PC ist nicht erreichbar."
            }
            r
        }
    }
}
