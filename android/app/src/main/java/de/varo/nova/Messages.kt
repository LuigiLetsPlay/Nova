package de.varo.nova

import android.app.Notification
import android.app.RemoteInput
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.ContactsContract
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification

/**
 * Schnellantworten wie bei einer Smartwatch: Nova liest eingehende Nachrichten aus den Benachrichtigungen
 * (WhatsApp, Discord, Telegram, SMS …) und antwortet über deren eingebaute „Antworten“-Funktion.
 * Das ist derselbe offizielle Weg, den Uhren nutzen – es wird keine App ferngesteuert.
 */
class Messages : NotificationListenerService() {
    class Incoming(
        val app: String,
        val pkg: String,
        val from: String,
        val text: String,
        val time: Long,
        val reply: Notification.Action?,
    )

    companion object {
        private val APPS = mapOf(
            "com.whatsapp" to "WhatsApp",
            "com.whatsapp.w4b" to "WhatsApp Business",
            "com.discord" to "Discord",
            "org.telegram.messenger" to "Telegram",
            "org.thoughtcrime.securesms" to "Signal",
            "com.google.android.apps.messaging" to "SMS",
            "com.samsung.android.messaging" to "SMS",
            "com.instagram.android" to "Instagram",
            "com.facebook.orca" to "Messenger",
            "com.snapchat.android" to "Snapchat",
        )

        @Volatile var connected = false
            private set
        private val recent = ArrayList<Incoming>()

        fun list(): List<Incoming> = synchronized(recent) { recent.toList().sortedByDescending { it.time } }

        fun isEnabled(context: Context): Boolean {
            val flat = android.provider.Settings.Secure.getString(context.contentResolver, "enabled_notification_listeners") ?: return false
            return flat.contains(context.packageName)
        }

        /** Letzte Nachrichten als Text für Nova. */
        fun summary(max: Int = 10): String {
            val l = list().take(max)
            if (l.isEmpty()) return if (connected) "Keine neuen Nachrichten." else "Ich habe keinen Zugriff auf Benachrichtigungen (in der Nova-App erlauben)."
            val now = System.currentTimeMillis()
            return l.joinToString("\n") { "${it.app}, ${it.from} (vor ${(now - it.time) / 60_000} min): ${it.text.take(300)}" }
        }

        /** Antwortet an jemanden, der kürzlich geschrieben hat. */
        fun reply(context: Context, to: String, text: String, app: String?): String {
            val want = to.lowercase().trim()
            val hit = list().firstOrNull { m ->
                m.reply != null && m.from.lowercase().contains(want) && (app.isNullOrBlank() || m.app.lowercase().contains(app.lowercase()))
            } ?: return "Von „$to“ ist gerade keine Nachricht mit Antwort-Funktion da. Sie muss als Benachrichtigung auf dem Handy angekommen sein."
            val action = hit.reply!!
            val inputs = action.remoteInputs ?: return "Diese Nachricht lässt keine Schnellantwort zu."
            val intent = Intent()
            val bundle = Bundle()
            inputs.forEach { bundle.putCharSequence(it.resultKey, text) }
            RemoteInput.addResultsToIntent(inputs, intent, bundle)
            return try {
                action.actionIntent.send(context, 0, intent)
                synchronized(recent) { recent.removeAll { it.from == hit.from && it.pkg == hit.pkg } }
                "Gesendet an ${hit.from} (${hit.app})."
            } catch (e: Exception) {
                "Senden ging nicht: ${e.message}"
            }
        }

        /** WhatsApp-Chat mit vorbereitetem Text öffnen (Senden tippt er selbst – so verlangt es WhatsApp). */
        fun whatsapp(context: Context, contact: String, text: String): String {
            val number = findNumber(context, contact) ?: return "Ich finde „$contact“ nicht in deinen Kontakten (oder mir fehlt der Kontakte-Zugriff)."
            val digits = number.filter { it.isDigit() || it == '+' }.let { if (it.startsWith("0") && !it.startsWith("00")) "+49" + it.drop(1) else it }
                .removePrefix("+").let { if (it.startsWith("00")) it.drop(2) else it }
            val uri = Uri.parse("https://api.whatsapp.com/send?phone=$digits&text=${Uri.encode(text)}")
            return try {
                context.startActivity(Intent(Intent.ACTION_VIEW, uri).setPackage("com.whatsapp").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                "WhatsApp ist mit dem Text an $contact offen. Er muss nur noch auf Senden tippen."
            } catch (e: Exception) {
                "WhatsApp ließ sich nicht öffnen."
            }
        }

        private fun findNumber(context: Context, name: String): String? = runCatching {
            context.contentResolver.query(
                ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
                arrayOf(ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME, ContactsContract.CommonDataKinds.Phone.NUMBER),
                "${ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME} LIKE ?", arrayOf("%$name%"), null,
            )?.use { c -> if (c.moveToFirst()) c.getString(1) else null }
        }.getOrNull()
    }

    override fun onListenerConnected() { connected = true }
    override fun onListenerDisconnected() { connected = false }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        val app = APPS[sbn.packageName] ?: return
        val n = sbn.notification
        if (n.flags and Notification.FLAG_GROUP_SUMMARY != 0) return
        val extras = n.extras
        val from = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString() ?: return
        val messages = extras.getParcelableArray(Notification.EXTRA_MESSAGES)
        val text = (messages?.lastOrNull() as? Bundle)?.getCharSequence("text")?.toString()
            ?: extras.getCharSequence(Notification.EXTRA_TEXT)?.toString() ?: return
        val reply = n.actions?.firstOrNull { a -> a.remoteInputs?.any { it.allowFreeFormInput } == true }
        synchronized(recent) {
            recent.removeAll { it.pkg == sbn.packageName && it.from == from && it.text == text }
            recent.add(Incoming(app, sbn.packageName, from, text, sbn.postTime, reply))
            while (recent.size > 30) recent.removeAt(0)
        }
    }
}
