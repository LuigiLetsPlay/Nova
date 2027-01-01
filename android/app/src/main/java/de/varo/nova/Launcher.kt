package de.varo.nova

import android.app.ActivityOptions
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioManager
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

    suspend fun play(ctx: Context, query: String?): String {
        val spotify = ctx.packageManager.getLaunchIntentForPackage("com.spotify.music") != null
        if (query.isNullOrBlank()) {
            mediaKey(ctx, KeyEvent.KEYCODE_MEDIA_PLAY)
            return "Musik läuft."
        }
        val intent = Intent("android.media.action.MEDIA_PLAY_FROM_SEARCH").putExtra("query", query)
            .putExtra("android.intent.extra.focus", "vnd.android.cursor.item/*")
        if (spotify) intent.setPackage("com.spotify.music")
        runCatching { start(ctx, intent) }.exceptionOrNull()?.let { return "Konnte die Musik nicht starten (${it.message})." }
        if (spotify && cameUp("com.spotify.music", 4000) == false)
            return "Spotify ging nicht auf. Erlaub in der Nova-App „Handy steuern“, dann klappt es."
        return "Ich spiele $query."
    }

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
