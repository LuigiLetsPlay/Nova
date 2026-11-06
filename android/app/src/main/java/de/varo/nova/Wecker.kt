package de.varo.nova

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle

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

/** Startet Nova nach dem Einschalten des Handys und nach einem Update von selbst (unsichtbar, bis er gebraucht wird). */
class Autostart : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val prefs = Prefs(context)
        if (!prefs.autostart) return
        runCatching { NovaService.start(context) }
    }
}
