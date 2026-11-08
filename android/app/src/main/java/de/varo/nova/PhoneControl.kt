package de.varo.nova

import android.content.ComponentName
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.CalendarContract
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.text.Normalizer
import java.text.SimpleDateFormat
import java.util.Locale

/**
 * Nova schickt nur etwas ab, wenn du es selbst gerade gesagt hast („schreib Luigi …“, „antworte ihr …“) oder
 * eine Rückfrage („Soll ich das schicken?“) mit Ja beantwortet hast. Eine Nachricht, die jemand anderes dir schickt,
 * kann Nova also nie dazu bringen, etwas zu versenden.
 */
object Sendeschutz {
    const val REFUSED = "Gesperrt: Abschicken geht nur, wenn er es selbst gerade gesagt hat. Frag ihn kurz, ob du es schicken sollst."
    private const val WINDOW_MS = 3 * 60_000L
    @Volatile private var until = 0L

    private val VERB = Regex(
        "\\b(schreib|schreibe|schreibt|schick|schicke|schickt|send|sende|senden|antwort|antworte|antworten|sag|sage|teil|teile|" +
            "poste|post|posten|kommentier|kommentiere|frag|frage|melde|meld|gib|nachricht|reply|text)\\w*",
    )
    private val YES = Regex("^(ja|jo|jap|jep|yes|okay|ok|klar|mach|machs|mach das|schick|schicks|send|passt|gerne|bitte|genau)\\b")

    private fun norm(s: String) = Normalizer.normalize(s.lowercase(), Normalizer.Form.NFC).trim()

    /** Ein Satz von ihm (nur seine Stimme). [lastReply] = was Nova davor gesagt hat. */
    fun command(text: String, lastReply: String) {
        val t = norm(text)
        val confirms = YES.containsMatchIn(t.removePrefix("nova").trim(' ', ',', '.')) && lastReply.trim().endsWith("?") &&
            VERB.containsMatchIn(norm(lastReply))
        until = if (VERB.containsMatchIn(t) || confirms) System.currentTimeMillis() + WINDOW_MS else 0L
    }

    /** Vom PC: dort hat er es gesagt (der PC prüft selbst). */
    fun grant(ok: Boolean) { until = if (ok) System.currentTimeMillis() + WINDOW_MS else 0L }

    fun allowed() = System.currentTimeMillis() < until
}

/** Werkzeuge, mit denen Nova das Handy bedient (Bedienungshilfe, Apps, Kalender, Nachrichten). */
object PhoneControl {
    /** Kennzeichen für ein Bild als Werkzeug-Ergebnis (siehe [Brain]). */
    const val IMAGE = "\u0000BILD:"

    private val APP_PACKAGES = mapOf(
        "whatsapp" to "com.whatsapp", "instagram" to "com.instagram.android", "insta" to "com.instagram.android",
        "tiktok" to "com.zhiliaoapp.musically", "discord" to "com.discord", "telegram" to "org.telegram.messenger",
        "snapchat" to "com.snapchat.android", "youtube" to "com.google.android.youtube", "spotify" to "com.spotify.music",
        "kalender" to "com.google.android.calendar", "google kalender" to "com.google.android.calendar",
    )

    private fun p(type: String, desc: String) = JSONObject().put("type", type).put("description", desc)

    private fun noHand() = "Ich habe noch keine Bedienungshilfe. Er muss sie einmal in der Nova-App unter „Handy steuern“ erlauben."

    fun installed(context: Context, pkg: String) = context.packageManager.getLaunchIntentForPackage(pkg) != null

    fun launch(context: Context, nameOrPkg: String): String {
        val want = nameOrPkg.lowercase().trim()
        val pm = context.packageManager
        val direct = APP_PACKAGES[want]?.let { pkg ->
            if (pkg == "com.zhiliaoapp.musically" && !installed(context, pkg) && installed(context, "com.ss.android.ugc.trill")) "com.ss.android.ugc.trill" else pkg
        } ?: want.takeIf { it.contains('.') }
        if (direct != null) pm.getLaunchIntentForPackage(direct)?.let {
            context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED))
            return "Geöffnet: ${runCatching { pm.getApplicationLabel(pm.getApplicationInfo(direct, 0)) }.getOrDefault(direct)}"
        }
        val apps = pm.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)
        val hit = apps.minByOrNull { info ->
            val label = info.loadLabel(pm).toString().lowercase()
            when {
                label == want -> 0
                label.startsWith(want) -> 1
                label.contains(want) -> 2
                else -> 99
            }
        }?.takeIf { it.loadLabel(pm).toString().lowercase().contains(want) } ?: return "Keine App namens „$nameOrPkg“ gefunden."
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            .setComponent(ComponentName(hit.activityInfo.packageName, hit.activityInfo.name))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
        context.startActivity(intent)
        return "Geöffnet: ${hit.loadLabel(pm)}"
    }

    /** Kalender-App öffnen (Google Kalender, sonst die des Herstellers), optional an einem Tag. */
    fun openCalendar(context: Context, date: String?): String {
        val millis = date?.takeIf { it.isNotBlank() }?.let { d ->
            listOf("yyyy-MM-dd", "dd.MM.yyyy", "d.M.yyyy").firstNotNullOfOrNull { f ->
                runCatching { SimpleDateFormat(f, Locale.GERMAN).parse(d.trim())?.time }.getOrNull()
            }
        } ?: System.currentTimeMillis()
        val uri = ContentUris.appendId(CalendarContract.CONTENT_URI.buildUpon().appendPath("time"), millis).build()
        val view = Intent(Intent.ACTION_VIEW).setData(uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (installed(context, "com.google.android.calendar")) view.setPackage("com.google.android.calendar")
        return try {
            context.startActivity(view)
            "Kalender ist offen."
        } catch (e: Exception) {
            runCatching {
                context.startActivity(Intent(Intent.ACTION_VIEW).setData(uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                "Kalender ist offen."
            }.getOrDefault("Ich finde keine Kalender-App auf dem Handy.")
        }
    }

    /** Termine aus dem Handy-Kalender (Google Kalender) der nächsten Tage – nur wenn er Kalender-Zugriff erlaubt hat. */
    fun phoneEvents(context: Context, days: Int): String {
        if (context.checkSelfPermission(android.Manifest.permission.READ_CALENDAR) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            return "Kein Zugriff auf den Handy-Kalender (in der Nova-App unter „Handy steuern“ erlauben). Novas eigener Kalender: kalender_anzeigen."
        }
        val now = System.currentTimeMillis()
        val b = CalendarContract.Instances.CONTENT_URI.buildUpon()
        ContentUris.appendId(b, now); ContentUris.appendId(b, now + days * 86_400_000L)
        val f = SimpleDateFormat("EEE dd.MM. HH:mm", Locale.GERMAN)
        val out = StringBuilder()
        runCatching {
            context.contentResolver.query(
                b.build(), arrayOf(CalendarContract.Instances.TITLE, CalendarContract.Instances.BEGIN, CalendarContract.Instances.ALL_DAY),
                null, null, "${CalendarContract.Instances.BEGIN} ASC",
            )?.use { c ->
                while (c.moveToNext() && out.length < 3000) {
                    val allDay = c.getInt(2) == 1
                    out.append(if (allDay) SimpleDateFormat("EEE dd.MM.", Locale.GERMAN).format(c.getLong(1)) + " ganztägig" else f.format(c.getLong(1)))
                        .append(": ").append(c.getString(0) ?: "(ohne Titel)").append('\n')
                }
            }
        }
        return out.toString().trim().ifEmpty { "Keine Termine im Handy-Kalender in den nächsten $days Tagen." }
    }

    /**
     * Neue Nachricht an jemanden: zuerst die Schnellantwort (hat die Person gerade geschrieben), sonst WhatsApp
     * direkt, Instagram über den Direktlink; für alles andere navigiert Nova selbst mit den Bildschirm-Werkzeugen.
     */
    suspend fun sendMessage(context: Context, app: String, to: String, text: String): String {
        if (!Sendeschutz.allowed()) return Sendeschutz.REFUSED
        val a = app.lowercase().trim()
        if (Messages.canQuickReply(to, a.ifBlank { null })) return Messages.reply(context, to, text, a.ifBlank { null })
        return when {
            a.isBlank() || a.startsWith("whats") -> withContext(Dispatchers.Main) { Messages.whatsapp(context, to, text) }
            a.startsWith("insta") && Hand.instance != null && !to.contains(' ') -> {
                // ig.me/m/<benutzername> öffnet direkt den Chat
                runCatching {
                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://ig.me/m/${to.trim().removePrefix("@")}"))
                        .setPackage("com.instagram.android").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }.onFailure { return "Instagram ließ sich nicht öffnen." }
                delay(2500)
                val hand = Hand.instance ?: return noHand()
                hand.type(null, text).let { if (!it.startsWith("Eingetippt")) return "Der Instagram-Chat ist offen, aber $it Navigier selbst mit bildschirm_lesen." }
                delay(400)
                val send = hand.waitFor("Senden", 2500) ?: hand.waitFor("Send", 800)
                    ?: return "Text steht im Instagram-Chat, aber ich finde den Senden-Knopf nicht. Lies den Bildschirm und tippe ihn an."
                if (hand.click(send)) "An ${to.trim()} auf Instagram gesendet." else "Senden-Knopf ließ sich nicht drücken."
            }
            else -> {
                if (Hand.instance == null) return noHand()
                val opened = launch(context, app)
                "$opened. Jetzt selbst navigieren: bildschirm_lesen, die Person suchen/antippen, mit eingeben den Text " +
                    "schreiben und den Senden-Knopf antippen (Senden ist für diesen Auftrag freigegeben). Danach kurz prüfen, ob es raus ist."
            }
        }
    }

    /** Nach einer Aktion gleich den neuen Bildschirm mitliefern: spart der KI eine ganze Runde (schneller). */
    suspend fun withScreen(r: String, waitMs: Long = 700): String {
        delay(waitMs)
        val h = Hand.instance ?: return r
        val screen = runCatching { h.readScreen() }.getOrNull() ?: return r
        return "$r\n\nNeuer Bildschirm (nicht extra lesen):\n$screen"
    }

    fun tools(context: Context): List<Tool> = listOf(
        Tool(
            "bildschirm_lesen",
            "Liest, was gerade auf seinem Handy-Bildschirm steht: nummerierte Elemente (Knöpfe, Texte, Felder) mit Position. " +
                "Grundlage fürs Steuern: danach tippen/eingeben per Nummer. tippen, eingeben, wischen und handy_taste liefern " +
                "den neuen Bildschirm schon mit – dann nicht extra lesen.",
            JSONObject(), emptyList(),
        ) { Hand.instance?.readScreen() ?: noHand() },
        Tool(
            "bildschirm_ansehen",
            "Macht ein Bildschirmfoto vom Handy und zeigt es dir (wenn bildschirm_lesen nicht reicht, z. B. bei Bildern, Videos, TikTok).",
            JSONObject(), emptyList(),
        ) {
            val h = Hand.instance ?: return@Tool noHand()
            val shot = h.screenshot() ?: return@Tool "Bildschirmfoto geht erst ab Android 11 (oder gerade nicht erlaubt). Nimm bildschirm_lesen."
            IMAGE + shot.first + "\n" + shot.second
        },
        Tool(
            "tippen", "Tippt auf dem Handy ein Element an: Nummer aus bildschirm_lesen (z. B. „12“) oder seine Beschriftung.",
            JSONObject().put("element", p("string", "Nummer oder Beschriftung")).put("lange", p("boolean", "true = lange drücken")),
            listOf("element"),
        ) { a ->
            val h = Hand.instance ?: return@Tool noHand()
            val r = if (a.optBoolean("lange")) h.longPress(a.optString("element")) else h.tap(a.optString("element"), Sendeschutz.allowed())
            withScreen(r)
        },
        Tool(
            "tippen_bei", "Tippt an eine Bildschirm-Position (Pixel, wie bei bildschirm_lesen @x,y). Nur wenn es kein Element dafür gibt.",
            JSONObject().put("x", p("integer", "")).put("y", p("integer", "")), listOf("x", "y"),
        ) { a ->
            val h = Hand.instance ?: return@Tool noHand()
            val r = if (h.tapAt(a.optDouble("x").toFloat(), a.optDouble("y").toFloat())) "Angetippt." else "Ging nicht."
            withScreen(r)
        },
        Tool(
            "eingeben", "Schreibt Text in ein Eingabefeld auf dem Handy (ohne element: das aktive/erste Feld). abschicken = Enter drücken.",
            JSONObject().put("text", p("string", "")).put("element", p("string", "Optional: Nummer des Feldes"))
                .put("abschicken", p("boolean", "Optional: danach Enter (z. B. Suche starten)")),
            listOf("text"),
        ) { a ->
            val h = Hand.instance ?: return@Tool noHand()
            var r = h.type(a.optString("element").ifBlank { null }, a.optString("text"))
            if (a.optBoolean("abschicken") && r.startsWith("Eingetippt")) {
                // Enter in einer Suche ist harmlos; in einem Chat wäre es Senden -> nur mit Freigabe
                val pkg = h.currentPackage
                val chatApp = Messages.APPS.containsKey(pkg)
                r += " " + h.enter(!chatApp || Sendeschutz.allowed())
            }
            withScreen(r, 500)
        },
        Tool(
            "wischen", "Blättert/wischt auf dem Handy: runter (weiter, z. B. nächstes TikTok), hoch, links, rechts.",
            JSONObject().put("richtung", p("string", "runter/hoch/links/rechts")), listOf("richtung"),
        ) { a -> Hand.instance?.scroll(a.optString("richtung"))?.let { withScreen(it, 600) } ?: noHand() },
        Tool(
            "handy_taste", "Systemtaste am Handy: zurück, home, letzte_apps, benachrichtigungen, schnelleinstellungen, sperren.",
            JSONObject().put("taste", p("string", "")), listOf("taste"),
        ) { a -> Hand.instance?.global(a.optString("taste"))?.let { withScreen(it, 600) } ?: noHand() },
        Tool(
            "kalender_oeffnen", "Öffnet die Kalender-App auf dem Handy (Google Kalender), optional an einem Tag (JJJJ-MM-TT).",
            JSONObject().put("datum", p("string", "Optional")), emptyList(),
        ) { a -> withContext(Dispatchers.Main) { openCalendar(context, a.optString("datum")) } },
        Tool(
            "handy_kalender_lesen", "Liest die Termine aus dem Google-/Handy-Kalender (nicht Novas eigener Kalender).",
            JSONObject().put("tage", p("integer", "wie viele Tage voraus, Standard 7")), emptyList(),
        ) { a -> withContext(Dispatchers.IO) { phoneEvents(context, a.optInt("tage", 7).coerceIn(1, 60)) } },
        Tool(
            "nachricht_senden",
            "Schickt jemandem eine Nachricht (WhatsApp, Instagram, TikTok, Discord, Telegram …) – NUR wenn er es selbst gerade gesagt hat. " +
                "Bei Instagram ist „an“ am besten der Benutzername. Bei TikTok/Discord öffnet es die App, den Rest machst du mit bildschirm_lesen/tippen/eingeben.",
            JSONObject().put("app", p("string", "WhatsApp, Instagram, TikTok, Discord …")).put("an", p("string", "Name/Kontakt/Benutzername"))
                .put("text", p("string", "Die Nachricht, wie er sie haben will")),
            listOf("an", "text"),
        ) { a -> sendMessage(context, a.optString("app"), a.optString("an"), a.optString("text")) },
    )
}
