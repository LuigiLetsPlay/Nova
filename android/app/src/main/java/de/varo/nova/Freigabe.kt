package de.varo.nova

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings

/**
 * Einmal fragen: „Darf Nova dein Handy steuern?“ Bestätigt er, führt Nova der Reihe nach durch alle Freigaben,
 * die Android dafür verlangt (Android lässt manche nur in den Einstellungen selbst zu, nicht per Knopf in der App).
 * Bei jedem Zurückkommen in die App geht es mit dem nächsten fehlenden Schritt weiter.
 */
object Freigabe {
    private const val PREFS = "freigabe"

    private fun sp(a: Activity) = a.getSharedPreferences(PREFS, Activity.MODE_PRIVATE)

    fun missing(a: Activity): List<String> = buildList {
        if (!Messages.isEnabled(a)) add("Benachrichtigungen lesen")
        if (!Hand.isEnabled(a)) add("Bedienungshilfe (Handy steuern)")
        if (a.checkSelfPermission(Manifest.permission.READ_CONTACTS) != PackageManager.PERMISSION_GRANTED) add("Kontakte")
        if (a.checkSelfPermission(Manifest.permission.READ_CALENDAR) != PackageManager.PERMISSION_GRANTED) add("Kalender")
    }

    /** Aus onResume: beim ersten Mal fragen, danach den Assistenten fortsetzen. */
    fun onResume(a: Activity) {
        val s = sp(a)
        if (dialog?.isShowing == true) return
        if (missing(a).isEmpty()) { s.edit().putBoolean("laeuft", false).apply(); return }
        when {
            s.getBoolean("laeuft", false) -> next(a)
            !s.getBoolean("gefragt", false) -> ask(a)
        }
    }

    /** Fragt (auch über den Knopf in der App). */
    fun ask(a: Activity) {
        sp(a).edit().putBoolean("gefragt", true).apply()
        AlertDialog.Builder(a)
            .setTitle("Darf Nova dein Handy steuern?")
            .setMessage(
                "Dann kann Nova:\n\n" +
                    "• sehen, wer dir schreibt (WhatsApp, Instagram, TikTok, Discord …), es dir ansagen und dich später erinnern\n" +
                    "• Apps und den Kalender öffnen und darin für dich tippen, wischen und lesen\n" +
                    "• Nachrichten schicken – aber nur, wenn du es selbst sagst\n\n" +
                    "Android verlangt dafür ein paar Schalter in den Einstellungen. Ich führe dich Schritt für Schritt hin, " +
                    "du musst jeweils nur Nova einschalten und zurückkommen."
            )
            .setPositiveButton("Ja, erlauben") { _, _ -> sp(a).edit().putBoolean("laeuft", true).apply(); next(a) }
            .setNegativeButton("Später", null)
            .show().also { dialog = it }
    }

    private fun next(a: Activity) {
        val s = sp(a)
        if (dialog?.isShowing == true) return
        val permsMissing = a.checkSelfPermission(Manifest.permission.READ_CONTACTS) != PackageManager.PERMISSION_GRANTED ||
            a.checkSelfPermission(Manifest.permission.READ_CALENDAR) != PackageManager.PERMISSION_GRANTED
        if (permsMissing && !s.getBoolean("perm_einmal", false)) {
            // Danach kommt onResume wieder und es geht mit den Einstellungen weiter
            s.edit().putBoolean("perm_einmal", true).apply()
            a.requestPermissions(arrayOf(Manifest.permission.READ_CONTACTS, Manifest.permission.READ_CALENDAR), 41)
        } else afterPerms(a)
    }

    private var dialog: AlertDialog? = null

    private fun afterPerms(a: Activity) {
        when {
            !Messages.isEnabled(a) -> step(a, "Schritt: Benachrichtigungen",
                "Gleich öffnen sich die Einstellungen. Tippe auf „Nova“ und schalte den Zugriff ein. Danach einfach zurück.") {
                a.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
            }
            !Hand.isEnabled(a) -> step(a, "Schritt: Bedienungshilfe",
                "Gleich öffnen sich die Bedienungshilfen. Tippe auf „Installierte Apps“ (oder „Heruntergeladene Apps“) → „Nova – Handy steuern“ → einschalten.\n\n" +
                    "Ist der Schalter grau oder kommt „Eingeschränkte Einstellung“: Das ist Android 13+, weil Nova nicht aus dem Play Store kommt. " +
                    "Dann: Einstellungen → Apps → Nova → oben rechts ⋮ → „Eingeschränkte Einstellungen zulassen“ und nochmal versuchen. " +
                    "Ich kann dir diese Seite auch direkt öffnen.") {
                a.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
            }
            else -> {
                sp(a).edit().putBoolean("laeuft", false).apply()
                dialog = AlertDialog.Builder(a).setTitle("Fertig").setMessage("Nova hat jetzt Zugriff auf dein Handy. Sag zum Beispiel: „Nova, wer hat mir geschrieben?“ oder „Nova, öffne Instagram“.")
                    .setPositiveButton("Super", null).show()
            }
        }
    }

    private fun step(a: Activity, title: String, text: String, go: () -> Unit) {
        val b = AlertDialog.Builder(a).setTitle(title).setMessage(text)
            .setPositiveButton("Öffnen") { _, _ -> runCatching(go) }
            .setNegativeButton("Abbrechen") { _, _ -> sp(a).edit().putBoolean("laeuft", false).apply() }
        if (title.contains("Bedienungshilfe") && Build.VERSION.SDK_INT >= 33) {
            b.setNeutralButton("App-Info öffnen") { _, _ ->
                runCatching { a.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) }
            }
        }
        dialog = b.show()
    }
}
