package de.varo.nova

import android.app.ActivityOptions
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import kotlinx.coroutines.delay

/**
 * Apps und Musik direkt am Handy öffnen, ohne KI, und nachsehen, ob sie wirklich vorne sind.
 * (Aus der App 0.55.0 wiederhergestellt, der Quelltext war verloren.)
 */
object Launcher {
    private val KNOWN = mapOf(
        "whatsapp" to "com.whatsapp", "instagram" to "com.instagram.android", "spotify" to "com.spotify.music",
        "youtube" to "com.google.android.youtube", "tiktok" to "com.zhiliaoapp.musically", "snapchat" to "com.snapchat.android",
        "telegram" to "org.telegram.messenger", "discord" to "com.discord", "twitch" to "tv.twitch.android.app",
        "netflix" to "com.netflix.mediaclient", "maps" to "com.google.android.apps.maps", "google maps" to "com.google.android.apps.maps",
        "chrome" to "com.android.chrome", "gmail" to "com.google.android.gm", "youtube music" to "com.google.android.apps.youtube.music",
    )

    /** (Paket, Name) der App, die er meint, sonst null. */
    fun find(ctx: Context, name: String): Pair<String, String>? {
        val want = name.lowercase().trim().removeSuffix(" app").trim()
        if (want.isEmpty()) return null
        val pm = ctx.packageManager
        KNOWN[want]?.takeIf { pm.getLaunchIntentForPackage(it) != null }?.let { pkg ->
            return pkg to runCatching { pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString() }.getOrDefault(want)
        }
        return pm.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)
            .map { it to it.loadLabel(pm).toString() }
            .filter { (_, label) ->
                val l = label.lowercase()
                l.contains(want) || (want.contains(l) && l.length >= 3)
            }
            .minByOrNull { (_, label) -> if (label.lowercase() == want) 0 else label.length }
            ?.let { (info, label) -> info.activityInfo.packageName to label }
    }

    private fun start(ctx: Context, intent: Intent) {
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
        // Die Bedienungshilfe darf auch aus dem Hintergrund Apps öffnen
        Hand.instance?.let { h -> if (runCatching { h.startActivity(intent) }.isSuccess) return }
        if (Build.VERSION.SDK_INT >= 34) {
            val pi = PendingIntent.getActivity(ctx, intent.hashCode(), intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
            val opt = ActivityOptions.makeBasic()
            if (Build.VERSION.SDK_INT >= 35) opt.setPendingIntentCreatorBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
            opt.setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
            if (runCatching { pi.send(ctx, 0, null, null, null, null, opt.toBundle()) }.isSuccess) return
        }
        ctx.startActivity(intent)
    }

    /** Ist die App nach vorne gekommen? null = ohne Bedienungshilfe nicht feststellbar. */
    private suspend fun cameUp(pkg: String, ms: Long = 3000): Boolean? {
        val hand = Hand.instance ?: return null
        val until = SystemClock.uptimeMillis() + ms
        while (SystemClock.uptimeMillis() < until) {
            if (hand.rootInActiveWindow?.packageName?.toString() == pkg) return true
            delay(150)
        }
        return false
    }

    suspend fun open(ctx: Context, name: String): String {
        val (pkg, label) = find(ctx, name) ?: return "Ich finde keine App namens „$name“ auf deinem Handy."
        val intent = ctx.packageManager.getLaunchIntentForPackage(pkg) ?: return "$label lässt sich nicht starten."
        runCatching { start(ctx, intent) }.exceptionOrNull()?.let { return "$label ließ sich nicht öffnen (${it.message})." }
        return when (cameUp(pkg)) {
            true -> "$label ist offen."
            false -> "Android hat $label nicht nach vorne gelassen. Erlaub in der Nova-App „Handy steuern“, dann klappt das zuverlässig."
            null -> "Ich öffne $label."
        }
    }

    /** Was gerade wirklich läuft, aus der Medien-Anzeige von Android. */
    data class Lied(val titel: String, val von: String, val spielt: Boolean)

    /** Die Musik-App, die gerade dran ist (Spotify zuerst). null = nichts da oder kein Zugriff auf Benachrichtigungen. */
    private fun sitzung(ctx: Context): MediaController? = runCatching {
        val alle = ctx.getSystemService(MediaSessionManager::class.java).getActiveSessions(ComponentName(ctx, Messages::class.java))
        alle.firstOrNull { it.packageName == "com.spotify.music" } ?: alle.firstOrNull { it.playbackState?.state == PlaybackState.STATE_PLAYING } ?: alle.firstOrNull()
    }.getOrNull()

    private fun lied(c: MediaController?): Lied? = c?.let {
        val m = it.metadata
        Lied(m?.getString(MediaMetadata.METADATA_KEY_TITLE).orEmpty(), m?.getString(MediaMetadata.METADATA_KEY_ARTIST).orEmpty(), it.playbackState?.state == PlaybackState.STATE_PLAYING)
    }

    /** Passt das Lied zu dem, was er wollte? Mindestens die Hälfte seiner Wörter kommt in Titel oder Künstler vor. */
    fun passt(wunsch: String, l: Lied): Boolean {
        fun worte(t: String) = java.text.Normalizer.normalize(t.lowercase(), java.text.Normalizer.Form.NFD).replace(Regex("\\p{M}"), "")
            .split(Regex("[^a-z0-9]+")).filter { it.isNotEmpty() && it !in setOf("von", "der", "die", "das", "the", "by", "und", "and", "lied", "song", "bitte") }
        val will = worte(wunsch)
        val da = worte("${l.titel} ${l.von}").toSet()
        return will.isNotEmpty() && will.count { it in da } * 2 >= will.size
    }

    /** Ehrlich sagen, was läuft. Nie „läuft“, wenn es nicht nachgesehen ist. */
    fun ergebnis(wunsch: String, l: Lied?, zugriff: Boolean): String {
        val name = l?.let { "„${it.titel}“" + if (it.von.isNotBlank()) " von ${it.von}" else "" }
        return when {
            !zugriff -> "Ich habe „$wunsch“ angefragt. Ob es wirklich läuft, sehe ich nicht, dafür fehlt der Nova-App der Zugriff auf Benachrichtigungen."
            l == null || !l.spielt -> "Das hat nicht geklappt, es spielt gerade nichts."
            l.titel.isBlank() -> "Es spielt etwas, aber ich sehe nicht, welches Lied."
            passt(wunsch, l) -> "Es läuft $name."
            else -> "Gewünscht war „$wunsch“, es läuft aber $name. Ich bin nicht sicher, ob das passt."
        }
    }

    suspend fun play(ctx: Context, query: String?): String {
        val zugriff = Messages.isEnabled(ctx)
        if (query.isNullOrBlank()) {
            mediaKey(ctx, KeyEvent.KEYCODE_MEDIA_PLAY)
            if (!zugriff) return "Ich habe auf Abspielen gedrückt. Ob etwas läuft, sehe ich nicht."
            return warteAuf(ctx, 2500) { it.spielt }?.let { l -> if (l.titel.isBlank()) "Die Musik läuft." else "Es läuft „${l.titel}“${if (l.von.isNotBlank()) " von ${l.von}" else ""}." }
                ?: "Das hat nicht geklappt, es spielt gerade nichts."
        }
        val spotify = ctx.packageManager.getLaunchIntentForPackage("com.spotify.music") != null
        val vorher = lied(sitzung(ctx))
        val c = sitzung(ctx)?.takeIf { (!spotify || it.packageName == "com.spotify.music") && ((it.playbackState?.actions ?: 0) and PlaybackState.ACTION_PLAY_FROM_SEARCH) != 0L }
        // Läuft die Musik-App schon, geht es ohne sie nach vorne zu holen (auch mit gesperrtem Handy in der Tasche)
        if (c != null) {
            runCatching { c.transportControls.playFromSearch(query, null) }
            warteAuf(ctx, 2500) { it.spielt && (passt(query, it) || (vorher != null && it.titel != vorher.titel)) }?.let { return ergebnis(query, it, true) }
        }
        val intent = Intent("android.media.action.MEDIA_PLAY_FROM_SEARCH").putExtra("query", query)
            .putExtra("android.intent.extra.focus", "vnd.android.cursor.item/*")
        if (spotify) intent.setPackage("com.spotify.music")
        runCatching { start(ctx, intent) }.exceptionOrNull()?.let { return "Konnte die Musik nicht starten (${it.message})." }
        if (!zugriff) {
            if (spotify && cameUp("com.spotify.music", 4000) == false)
                return "Spotify ging nicht auf. Erlaub in der Nova-App „Handy steuern“, dann klappt es."
            return ergebnis(query, null, false)
        }
        val neu = warteAuf(ctx, 5000) { it.spielt && (passt(query, it) || it.titel != vorher?.titel) }
        return ergebnis(query, neu ?: lied(sitzung(ctx)), true)
    }

    /** Wartet, bis die Medien-Anzeige das Erwartete zeigt. null = kam nicht. */
    private suspend fun warteAuf(ctx: Context, ms: Long, ok: (Lied) -> Boolean): Lied? {
        val bis = SystemClock.uptimeMillis() + ms
        while (SystemClock.uptimeMillis() < bis) {
            lied(sitzung(ctx))?.takeIf(ok)?.let { return it }
            delay(120)
        }
        return null
    }

    /** Nach Pause, Weiter, Zurück: nachsehen, ob es gewirkt hat. */
    suspend fun nachsehen(ctx: Context, vorher: Lied?, m: Words.Media): String {
        if (m is Words.Media.Volume) return "Erledigt."
        if (!Messages.isEnabled(ctx)) return "Taste gedrückt. Ob es gewirkt hat, sehe ich nicht."
        if (m is Words.Media.Pause) return if (vorher?.spielt != true || warteAuf(ctx, 1500) { !it.spielt } != null) "Pausiert." else "Es spielt noch, die Pause hat nicht gewirkt."
        return warteAuf(ctx, 2000) { it.titel != vorher?.titel }?.let { "Jetzt läuft „${it.titel}“${if (it.von.isNotBlank()) " von ${it.von}" else ""}." } ?: "Es hat sich nichts geändert, es läuft noch dasselbe Lied."
    }

    fun laeuft(ctx: Context): Lied? = lied(sitzung(ctx))

    fun mediaKey(ctx: Context, code: Int) {
        val am = ctx.getSystemService(AudioManager::class.java)
        am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, code))
        am.dispatchMediaKeyEvent(KeyEvent(KeyEvent.ACTION_UP, code))
    }

    fun volume(ctx: Context, up: Boolean) {
        val am = ctx.getSystemService(AudioManager::class.java)
        repeat(2) { am.adjustStreamVolume(AudioManager.STREAM_MUSIC, if (up) AudioManager.ADJUST_RAISE else AudioManager.ADJUST_LOWER, AudioManager.FLAG_SHOW_UI) }
    }
}
