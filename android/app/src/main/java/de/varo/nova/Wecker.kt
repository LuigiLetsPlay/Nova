package de.varo.nova

import android.app.Activity
import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock

/**
 * Unsichtbares Fenster für einen Augenblick: Solange es offen ist, darf Nova das Mikrofon einschalten, auch wenn
 * er gerade von selbst aufs Handy gekommen ist. Schließt sich sofort wieder.
 */
class Wecker : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        NovaService.start(this, NovaService.ACTION_MIC)
        window.decorView.postDelayed({ finish(); overridePendingTransition(0, 0) }, 300)
    }
}

/**
 * Startet Nova nach dem Einschalten des Handys und nach einem Update von selbst (unsichtbar, bis er gebraucht wird).
 * Außerdem ein Wachhund: Alle 15 Minuten prüft er, ob Nova noch läuft, und startet ihn sonst neu (falls Android oder
 * der Hersteller ihn beendet hat). Das darf Android, weil Nova vom Akkusparen ausgenommen ist.
 */
class Autostart : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val prefs = Prefs(context)
        if (!prefs.autostart) return
        if (intent.action == WACHHUND && NovaService.running) return
        runCatching { NovaService.start(context, NovaService.ACTION_START) }
        schedule(context)
    }

    companion object {
        const val WACHHUND = "de.varo.nova.WACHHUND"

        private fun pending(context: Context, code: Int) = PendingIntent.getBroadcast(
            context, code, Intent(context, Autostart::class.java).setAction(WACHHUND),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        fun schedule(context: Context) {
            val am = context.getSystemService(AlarmManager::class.java) ?: return
            runCatching {
                am.setInexactRepeating(
                    AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + 15 * 60_000L,
                    AlarmManager.INTERVAL_FIFTEEN_MINUTES, pending(context, 1),
                )
            }
        }

        /** Einmal in ein paar Sekunden (nach dem Wegwischen). */
        fun soon(context: Context) {
            val am = context.getSystemService(AlarmManager::class.java) ?: return
            runCatching { am.set(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime() + 3_000, pending(context, 2)) }
        }
    }
}
