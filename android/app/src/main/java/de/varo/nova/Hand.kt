package de.varo.nova

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.ComponentName
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Path
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.util.Base64
import android.view.Display
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import java.io.ByteArrayOutputStream
import kotlin.coroutines.resume

/**
 * Novas Hand am Handy: eine Bedienungshilfe (wie sie auch Sprachsteuerungen nutzen). Nova liest damit, was auf dem
 * Bildschirm steht, tippt Knöpfe an, schreibt in Felder und wischt. Alles läuft über Android selbst, nicht über
 * einen Finger – du kannst das Handy währenddessen sehen und jederzeit selbst eingreifen.
 *
 * Senden ist geschützt: Knöpfe wie „Senden“ drückt Nova nur, wenn du gerade selbst gesagt hast, dass er etwas
 * schicken soll (siehe [Sendeschutz]).
 */
class Hand : AccessibilityService() {
    companion object {
        @Volatile var instance: Hand? = null
            private set

        fun isEnabled(context: Context): Boolean {
            val flat = Settings.Secure.getString(context.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES) ?: return false
            val me = ComponentName(context, Hand::class.java)
            return flat.split(':').any { ComponentName.unflattenFromString(it) == me }
        }

        private val SEND_WORDS = listOf("senden", "send", "abschicken", "schicken", "posten", "post", "teilen", "share", "veröffentlichen", "antworten")
        fun looksLikeSend(label: String): Boolean {
            val l = label.lowercase()
            return SEND_WORDS.any { l == it || l.startsWith("$it ") || l.endsWith(" $it") } || l.endsWith(":id/send") || l.contains("send_button") ||
                l.endsWith(":id/send_btn") || l.contains("composer_send")
        }
    }

    /** Die Elemente der letzten Bildschirm-Auslesung, nach Nummer. */
    private val lastNodes = HashMap<Int, AccessibilityNodeInfo>()
    @Volatile var currentPackage: String = ""
        private set

    override fun onServiceConnected() {
        instance = this
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event?.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) {
            event.packageName?.toString()?.let { if (it != packageName && it != "com.android.systemui") currentPackage = it }
        }
    }

    override fun onInterrupt() {}

    override fun onDestroy() {
        instance = null
        super.onDestroy()
    }

    private fun root(): AccessibilityNodeInfo? = rootInActiveWindow
        ?: windows.firstOrNull { it.isActive }?.root
        ?: windows.firstOrNull()?.root

    private fun label(n: AccessibilityNodeInfo): String {
        val t = n.text?.toString()?.trim().orEmpty()
        val d = n.contentDescription?.toString()?.trim().orEmpty()
        val h = if (Build.VERSION.SDK_INT >= 26) n.hintText?.toString()?.trim().orEmpty() else ""
        return listOf(t, d, h).filter { it.isNotEmpty() }.distinct().joinToString(" · ")
    }

    private fun kind(n: AccessibilityNodeInfo): String {
        val c = n.className?.toString().orEmpty()
        return when {
            n.isEditable -> "Feld"
            c.endsWith("CheckBox") || c.endsWith("Switch") || n.isCheckable -> if (n.isChecked) "Schalter an" else "Schalter aus"
            c.endsWith("Button") || c.endsWith("ImageButton") -> "Knopf"
            c.endsWith("ImageView") && n.isClickable -> "Bild-Knopf"
            n.isClickable -> "antippbar"
            else -> "Text"
        }
    }

    /**
     * Liest den Bildschirm als kurze Liste: Nummer, Art, Beschriftung, Position. Nova tippt danach per Nummer.
     */
    fun readScreen(max: Int = 160): String {
        lastNodes.clear()
        val r = root() ?: return "Ich sehe gerade keinen Bildschirm (Handy gesperrt oder Bedienungshilfe noch nicht bereit)."
        val pkg = r.packageName?.toString().orEmpty()
        val appName = runCatching { packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString() }.getOrDefault(pkg)
        val out = StringBuilder("App: $appName ($pkg)\n")
        var nr = 0
        val rect = Rect()
        fun walk(n: AccessibilityNodeInfo?, depth: Int) {
            if (n == null || nr >= max || depth > 40) return
            if (!n.isVisibleToUser) return
            val l = label(n)
            val interesting = l.isNotEmpty() || n.isEditable || (n.isClickable && n.childCount == 0) || n.isScrollable
            if (interesting) {
                nr++
                lastNodes[nr] = n
                n.getBoundsInScreen(rect)
                val extra = buildList {
                    if (n.isScrollable) add("scrollbar")
                    if (n.isFocused) add("aktiv")
                    if (n.isSelected) add("ausgewählt")
                    n.viewIdResourceName?.substringAfter(":id/")?.takeIf { it.isNotBlank() }?.let { add("id $it") }
                }.joinToString(", ")
                out.append("[$nr] ${kind(n)} „${l.take(120)}“ @${rect.centerX()},${rect.centerY()}")
                if (extra.isNotEmpty()) out.append(" ($extra)")
                out.append('\n')
            }
            for (i in 0 until n.childCount) walk(n.getChild(i), depth + 1)
        }
        walk(r, 0)
        if (nr == 0) out.append("(Keine lesbaren Elemente – evtl. ein Video oder Spiel. Nimm bildschirm_ansehen.)\n")
        if (nr >= max) out.append("(Liste gekürzt – scroll oder schau genauer hin.)\n")
        return out.toString().trim()
    }

    private fun find(target: String): AccessibilityNodeInfo? {
        target.trim().removePrefix("[").removeSuffix("]").toIntOrNull()?.let { return lastNodes[it] }
        val want = target.lowercase().trim()
        val r = root() ?: return null
        var best: AccessibilityNodeInfo? = null
        var bestScore = 99
        fun walk(n: AccessibilityNodeInfo?, depth: Int) {
            if (n == null || depth > 40 || !n.isVisibleToUser) return
            val l = label(n).lowercase()
            val id = n.viewIdResourceName?.lowercase().orEmpty()
            val score = when {
                l == want -> 0
                l.split(" · ").any { it == want } -> 1
                id.endsWith(":id/$want") -> 1
                l.startsWith(want) -> 2
                l.contains(want) -> 3
                else -> 99
            }
            if (score < bestScore) { best = n; bestScore = score }
            for (i in 0 until n.childCount) walk(n.getChild(i), depth + 1)
        }
        walk(r, 0)
        return best
    }

    private fun describe(n: AccessibilityNodeInfo): String = (label(n) + " " + n.viewIdResourceName.orEmpty()).trim()

    /** Tippt ein Element an (Nummer aus der letzten Auslesung oder Beschriftung). */
    suspend fun tap(target: String, sendOk: Boolean): String {
        val n = find(target) ?: return "Kein Element „$target“ gefunden. Lies den Bildschirm neu."
        val what = describe(n)
        if (looksLikeSend(what) && !sendOk) return Sendeschutz.REFUSED
        val vorher = bildschirmStand()
        var c: AccessibilityNodeInfo? = n
        while (c != null && !c.isClickable) c = c.parent
        if (c != null && c.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return nachgesehen(vorher, "Angetippt: ${label(n).ifEmpty { what }.take(60)}")
        val r = Rect().also { n.getBoundsInScreen(it) }
        return if (tapAt(r.centerX().toFloat(), r.centerY().toFloat())) nachgesehen(vorher, "Angetippt (per Geste): ${label(n).take(60)}") else "NICHT GESCHAFFT: Antippen ging nicht."
    }

    /** Kurzer Fingerabdruck des Bildschirms (App + sichtbare Beschriftungen und Zustände), um „hat sich was getan?“ zu prüfen. */
    private fun bildschirmStand(): Int {
        val r = root() ?: return 0
        val sb = StringBuilder(r.packageName?.toString().orEmpty())
        var n = 0
        fun walk(x: AccessibilityNodeInfo?, depth: Int) {
            if (x == null || n > 300 || depth > 40 || !x.isVisibleToUser) return
            n++
            sb.append('|').append(label(x)).append(x.isChecked).append(x.isSelected).append(x.isFocused)
            for (i in 0 until x.childCount) walk(x.getChild(i), depth + 1)
        }
        walk(r, 0)
        return sb.toString().hashCode()
    }

    /** Nachprüfen: Hat sich der Bildschirm nach dem Antippen verändert? Nur dann ist es bestätigt. */
    private suspend fun nachgesehen(vorher: Int, was: String): String {
        for (i in 0 until 6) {
            delay(150)
            if (bildschirmStand() != vorher) return "GEPRÜFT: $was – der Bildschirm hat sich danach verändert."
        }
        return "NICHT GEPRÜFT: $was – aber am Bildschirm hat sich nichts verändert. Lies ihn neu, bevor du „erledigt“ sagst."
    }

    suspend fun longPress(target: String): String {
        val n = find(target) ?: return "Kein Element „$target“ gefunden."
        var c: AccessibilityNodeInfo? = n
        while (c != null && !c.isLongClickable) c = c.parent
        if (c != null && c.performAction(AccessibilityNodeInfo.ACTION_LONG_CLICK)) return "Lange gedrückt."
        val r = Rect().also { n.getBoundsInScreen(it) }
        return if (gesture(r.centerX().toFloat(), r.centerY().toFloat(), r.centerX().toFloat(), r.centerY().toFloat(), 900)) "Lange gedrückt." else "Ging nicht."
    }

    /** Schreibt Text in ein Feld (ohne Nummer: das aktive oder erste Eingabefeld). */
    fun type(target: String?, text: String): String {
        val n = if (!target.isNullOrBlank()) find(target) else null
        val field = n?.takeIf { it.isEditable } ?: root()?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)?.takeIf { it.isEditable }
            ?: firstEditable(root()) ?: return "Kein Eingabefeld gefunden."
        field.performAction(AccessibilityNodeInfo.ACTION_FOCUS)
        field.performAction(AccessibilityNodeInfo.ACTION_CLICK)
        val args = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, args)) return "NICHT GESCHAFFT: Das Feld nimmt keinen Text an."
        // Nachprüfen: Steht der Text jetzt wirklich im Feld?
        field.refresh()
        val drin = field.text?.toString().orEmpty()
        val stueck = text.trim().take(20)
        return if (stueck.isEmpty() || drin.contains(stueck, ignoreCase = true)) "GEPRÜFT: Eingetippt – der Text steht im Feld."
        else "NICHT GESCHAFFT: Eingetippt, aber im Feld steht danach „${drin.take(40)}“ statt des Textes."
    }

    private fun firstEditable(n: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
        if (n == null) return null
        if (n.isEditable && n.isVisibleToUser) return n
        for (i in 0 until n.childCount) firstEditable(n.getChild(i))?.let { return it }
        return null
    }

    /** Eingabe abschicken (Enter auf der Tastatur). */
    fun enter(sendOk: Boolean): String {
        if (!sendOk) return Sendeschutz.REFUSED
        if (Build.VERSION.SDK_INT < 30) return "Enter geht erst ab Android 11. Tippe den Senden-Knopf an."
        val f = root()?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return "Kein aktives Feld."
        return if (f.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)) "Enter gedrückt." else "Enter ging nicht."
    }

    /** Blättern: hoch / runter / links / rechts. */
    suspend fun scroll(direction: String): String {
        val d = direction.lowercase()
        val forward = d.startsWith("r") && !d.startsWith("re") || d.startsWith("unt") || d.startsWith("dow") || d.startsWith("weiter") || d == "rechts"
        fun scrollable(n: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
            if (n == null || !n.isVisibleToUser) return null
            if (n.isScrollable) return n
            for (i in 0 until n.childCount) scrollable(n.getChild(i))?.let { return it }
            return null
        }
        val horizontal = d.startsWith("l") || d.startsWith("re")
        if (!horizontal) {
            scrollable(root())?.let {
                if (it.performAction(if (forward) AccessibilityNodeInfo.ACTION_SCROLL_FORWARD else AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)) {
                    delay(500); return "Geblättert."
                }
            }
        }
        // Wischgeste über die Bildschirmmitte (z. B. TikTok: nach oben wischen = nächstes Video)
        val dm = resources.displayMetrics
        val w = dm.widthPixels.toFloat(); val h = dm.heightPixels.toFloat()
        val ok = when {
            d.startsWith("l") -> gesture(w * 0.2f, h * 0.5f, w * 0.8f, h * 0.5f, 300) // Inhalt nach links holen
            d.startsWith("re") -> gesture(w * 0.8f, h * 0.5f, w * 0.2f, h * 0.5f, 300)
            forward -> gesture(w * 0.5f, h * 0.75f, w * 0.5f, h * 0.25f, 300)
            else -> gesture(w * 0.5f, h * 0.25f, w * 0.5f, h * 0.75f, 300)
        }
        delay(600)
        return if (ok) "Gewischt." else "Wischen ging nicht."
    }

    fun global(what: String): String {
        val w = what.lowercase()
        val action = when {
            w.startsWith("zur") || w == "back" -> GLOBAL_ACTION_BACK
            w.startsWith("home") || w.startsWith("start") -> GLOBAL_ACTION_HOME
            w.startsWith("letzte") || w.startsWith("recent") || w.startsWith("übersicht") -> GLOBAL_ACTION_RECENTS
            w.startsWith("benach") -> GLOBAL_ACTION_NOTIFICATIONS
            w.startsWith("schnell") -> GLOBAL_ACTION_QUICK_SETTINGS
            w.startsWith("sperr") && Build.VERSION.SDK_INT >= 28 -> GLOBAL_ACTION_LOCK_SCREEN
            else -> return "Kenne ich nicht. Möglich: zurück, home, letzte_apps, benachrichtigungen, schnelleinstellungen, sperren."
        }
        return if (performGlobalAction(action)) "Erledigt." else "Ging nicht."
    }

    suspend fun tapAt(x: Float, y: Float): Boolean = gesture(x, y, x, y, 60)

    suspend fun swipe(x1: Float, y1: Float, x2: Float, y2: Float): Boolean = gesture(x1, y1, x2, y2, 350)

    private suspend fun gesture(x1: Float, y1: Float, x2: Float, y2: Float, ms: Long): Boolean {
        val path = Path().apply { moveTo(x1, y1); lineTo(x2, y2) }
        val g = GestureDescription.Builder().addStroke(GestureDescription.StrokeDescription(path, 0, ms)).build()
        return suspendCancellableCoroutine { cont ->
            val ok = dispatchGesture(g, object : GestureResultCallback() {
                override fun onCompleted(d: GestureDescription?) { if (cont.isActive) cont.resume(true) }
                override fun onCancelled(d: GestureDescription?) { if (cont.isActive) cont.resume(false) }
            }, null)
            if (!ok && cont.isActive) cont.resume(false)
        }
    }

    /** Bildschirmfoto (Android 11+) als JPEG in Base64, verkleinert. Null, wenn es nicht geht. */
    suspend fun screenshot(): Pair<String, String>? {
        if (Build.VERSION.SDK_INT < 30) return null
        val bmp: Bitmap = suspendCancellableCoroutine { cont ->
            takeScreenshot(Display.DEFAULT_DISPLAY, mainExecutor, object : TakeScreenshotCallback {
                override fun onSuccess(result: ScreenshotResult) {
                    val hb = result.hardwareBuffer
                    val b = Bitmap.wrapHardwareBuffer(hb, result.colorSpace)?.copy(Bitmap.Config.ARGB_8888, false)
                    hb.close()
                    if (cont.isActive) cont.resume(b)
                }
                override fun onFailure(errorCode: Int) { if (cont.isActive) cont.resume(null) }
            })
        } ?: return null
        val scale = minOf(1f, 1280f / maxOf(bmp.width, bmp.height))
        val small = Bitmap.createScaledBitmap(bmp, (bmp.width * scale).toInt(), (bmp.height * scale).toInt(), true)
        val bos = ByteArrayOutputStream()
        small.compress(Bitmap.CompressFormat.JPEG, 70, bos)
        val note = "Bildschirm ${bmp.width}x${bmp.height}; das Bild ist auf ${small.width}x${small.height} verkleinert " +
            "(Faktor ${"%.3f".format(scale)}). Für tippen_bei rechne Bildkoordinaten durch diesen Faktor."
        return Base64.encodeToString(bos.toByteArray(), Base64.NO_WRAP) to note
    }

    /** Wartet, bis ein Element mit dieser Beschriftung/ID erscheint. */
    suspend fun waitFor(target: String, timeoutMs: Long): AccessibilityNodeInfo? {
        val end = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < end) {
            val r = root()
            val hit = r?.findAccessibilityNodeInfosByViewId(target)?.firstOrNull { it.isVisibleToUser }
                ?: if (!target.contains(":id/")) find(target)?.takeIf { label(it).lowercase().contains(target.lowercase()) } else null
            if (hit != null) return hit
            delay(250)
        }
        return null
    }

    fun click(n: AccessibilityNodeInfo): Boolean {
        var c: AccessibilityNodeInfo? = n
        while (c != null && !c.isClickable) c = c.parent
        return c?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
    }
}
