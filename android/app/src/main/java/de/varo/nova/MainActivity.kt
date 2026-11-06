package de.varo.nova

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.text.InputType
import android.util.TypedValue
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import kotlin.concurrent.thread

/** Einrichtung: Berechtigungen, Koppeln mit dem PC, Schlüssel, Nova starten. */
class MainActivity : Activity() {
    private lateinit var prefs: Prefs
    private lateinit var status: TextView
    private lateinit var permInfo: TextView
    private lateinit var pairInfo: TextView
    private lateinit var startBtn: Button

    private fun dp(v: Float) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, resources.displayMetrics).toInt()

    private fun text(s: String, size: Float = 15f, color: Int = Color.rgb(230, 237, 243), bold: Boolean = false) =
        TextView(this).apply {
            text = s; textSize = size; setTextColor(color)
            if (bold) typeface = Typeface.DEFAULT_BOLD
            setPadding(0, dp(6f), 0, dp(6f))
        }

    private fun heading(s: String) = text(s, 13f, Color.rgb(127, 227, 255), true).apply { setPadding(0, dp(22f), 0, dp(4f)) }

    private fun button(s: String, primary: Boolean = false, onClick: () -> Unit) = Button(this).apply {
        text = s; isAllCaps = false; textSize = 15f
        setTextColor(if (primary) Color.rgb(2, 3, 5) else Color.rgb(230, 237, 243))
        background = GradientDrawable().apply {
            cornerRadius = dp(12f).toFloat()
            setColor(if (primary) Color.rgb(127, 227, 255) else Color.rgb(22, 27, 34))
        }
        setOnClickListener { onClick() }
        layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(50f)).apply { topMargin = dp(8f) }
    }

    private fun field(hint: String, value: String = "", secret: Boolean = false, number: Boolean = false) = EditText(this).apply {
        this.hint = hint; setText(value); textSize = 15f
        setTextColor(Color.rgb(230, 237, 243)); setHintTextColor(Color.rgb(110, 118, 129))
        inputType = when {
            number -> InputType.TYPE_CLASS_NUMBER
            secret -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            else -> InputType.TYPE_CLASS_TEXT
        }
        background = GradientDrawable().apply { cornerRadius = dp(10f).toFloat(); setColor(Color.rgb(14, 17, 23)) }
        setPadding(dp(14f), dp(12f), dp(14f), dp(12f))
        layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(8f) }
    }

    @SuppressLint("UseSwitchCompatOrMaterialCode", "SetTextI18n")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20f), dp(28f), dp(20f), dp(40f))
        }
        col.addView(EyesView(this).apply { layoutParams = LinearLayout.LayoutParams(dp(84f), dp(84f)) })
        col.addView(text("Nova", 28f, bold = true))
        status = text("", 14f, Color.rgb(139, 148, 158))
        col.addView(status)
        startBtn = button("Nova starten", primary = true) { toggleNova() }
        col.addView(startBtn)

        col.addView(heading("1  BERECHTIGUNGEN"))
        permInfo = text("", 14f, Color.rgb(139, 148, 158))
        col.addView(permInfo)
        col.addView(button("Berechtigungen erteilen") { askPermissions() })

        col.addView(heading("2  MIT DEM PC KOPPELN"))
        col.addView(text("Am PC zu Nova sagen: „Verbinde mein Handy“ (oder Einstellungen → Handy verbinden). Den Code hier eingeben. Handy und PC müssen im selben WLAN sein.", 14f, Color.rgb(139, 148, 158)))
        val code = field("Code vom PC (6 Ziffern)", number = true)
        val host = field("IP-Adresse des PCs (leer = automatisch suchen)", prefs.pcHost)
        col.addView(code); col.addView(host)
        pairInfo = text("", 14f, Color.rgb(139, 148, 158))
        col.addView(button("Koppeln") { pair(code.text.toString(), host.text.toString()) })
        col.addView(pairInfo)

        val diag = text("", 14f, Color.rgb(139, 148, 158))
        col.addView(button("Verbindung zum PC testen") { testPc(diag) })
        col.addView(button("PC einschalten (Test)") { wakeTest(diag) })
        col.addView(diag)

        col.addView(heading("3  ZUHÖREN"))
        val always = Switch(this).apply {
            text = "Immer zuhören (auf „Nova“). Aus = nur nach Tippen aufs Symbol."
            setTextColor(Color.rgb(230, 237, 243)); textSize = 15f
            isChecked = prefs.listenMode == "immer"
            setOnCheckedChangeListener { _, on -> prefs.listenMode = if (on) "immer" else "tippen" }
        }
        col.addView(always)

        col.addView(heading("SCHLÜSSEL (KOMMEN BEIM KOPPELN VOM PC)"))
        val anth = field(if (prefs.anthropicKey.isNotEmpty()) "Claude-Schlüssel gespeichert" else "Claude API-Schlüssel", secret = true)
        val eleven = field(if (prefs.elevenKey.isNotEmpty()) "ElevenLabs-Schlüssel gespeichert" else "ElevenLabs API-Schlüssel", secret = true)
        val mac = field("MAC-Adresse des PCs (für Einschalten)", prefs.pcMac)
        col.addView(anth); col.addView(eleven); col.addView(mac)
        col.addView(button("Speichern") {
            if (anth.text.isNotBlank()) prefs.anthropicKey = anth.text.toString()
            if (eleven.text.isNotBlank()) prefs.elevenKey = eleven.text.toString()
            prefs.pcMac = mac.text.toString()
            anth.setText(""); eleven.setText("")
            pairInfo.text = "Gespeichert."
            refresh()
        })

        col.addView(text("\nTipp: Halte das Symbol gedrückt, um hierher zu kommen. Ziehen verschiebt es in eine andere Ecke.", 13f, Color.rgb(110, 118, 129)))
        setContentView(ScrollView(this).apply { setBackgroundColor(Color.rgb(2, 3, 5)); addView(col) })
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    @SuppressLint("SetTextI18n")
    private fun refresh() {
        status.text = if (NovaService.running) NovaService.status else "Nova schläft"
        startBtn.text = if (NovaService.running) "Nova beenden" else "Nova starten"
        val missing = mutableListOf<String>()
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) missing += "Mikrofon"
        if (!Settings.canDrawOverlays(this)) missing += "Über anderen Apps anzeigen"
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) missing += "Benachrichtigungen"
        val pm = getSystemService(PowerManager::class.java)
        if (!pm.isIgnoringBatteryOptimizations(packageName)) missing += "Akku nicht einschränken"
        permInfo.text = if (missing.isEmpty()) "Alles erteilt." else "Fehlt noch: ${missing.joinToString(", ")}"
        if (pairInfo.text.isNullOrEmpty()) {
            pairInfo.text = if (prefs.paired) "Gekoppelt mit ${prefs.pcName} (${prefs.pcHost})." else "Noch nicht gekoppelt."
        }
    }

    private fun askPermissions() {
        val perms = mutableListOf(Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= 33) perms += Manifest.permission.POST_NOTIFICATIONS
        val need = perms.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        when {
            need.isNotEmpty() -> requestPermissions(need.toTypedArray(), 1)
            !Settings.canDrawOverlays(this) ->
                startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName")))
            !getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName) ->
                startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")))
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        refresh()
        if (grantResults.all { it == PackageManager.PERMISSION_GRANTED }) askPermissions()
    }

    private fun toggleNova() {
        if (NovaService.running) {
            NovaService.start(this, NovaService.ACTION_STOP)
            status.postDelayed({ refresh() }, 500)
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED || !Settings.canDrawOverlays(this)) {
            permInfo.text = "Erst Mikrofon und „Über anderen Apps anzeigen“ erlauben."
            askPermissions()
            return
        }
        NovaService.start(this)
        status.postDelayed({ refresh() }, 800)
    }

    @SuppressLint("SetTextI18n")
    private fun testPc(out: TextView) {
        if (!prefs.paired) { out.text = "Erst koppeln."; return }
        out.text = "Prüfe ${prefs.pcHost} …"
        thread {
            val link = PcLink(this, prefs)
            val st = link.status()
            val msg = when {
                st != null -> "Alles gut: Nova am PC antwortet (${prefs.pcHost}). Nova lebt gerade ${if (st.ort == "pc") "am PC" else "auf dem Handy"}.\nMAC fürs Einschalten: ${prefs.pcMac.ifEmpty { "unbekannt" }}"
                else -> when (link.probe()) {
                    PcLink.Reach.PC_AN_NOVA_AUS -> "Der PC ist an, aber Nova läuft dort nicht. Nova am PC starten."
                    PcLink.Reach.NOVA -> "Nova am PC lehnt das Handy ab. Bitte neu koppeln."
                    PcLink.Reach.NICHT_ERREICHBAR -> "Der PC antwortet nicht (${prefs.pcHost}). Entweder ist er aus, oder die Windows-Firewall blockt: Am PC in Nova unter Einstellungen → Handy „Firewall & Einschalten einrichten“ klicken und mit Ja bestätigen."
                }
            }
            runOnUiThread { out.text = msg }
        }
    }

    @SuppressLint("SetTextI18n")
    private fun wakeTest(out: TextView) {
        if (prefs.pcMac.isEmpty()) { out.text = "MAC-Adresse fehlt: erst koppeln oder unten eintragen."; return }
        out.text = "Aufwach-Signal an ${prefs.pcMac} gesendet. Warte bis zu 3 Minuten …"
        thread {
            val link = PcLink(this, prefs)
            runCatching { link.wakePc() }
            var result = "Keine Reaktion. Prüfe: Wake-on-LAN im BIOS an, PC per LAN-Kabel verbunden, am PC einmal „Firewall & Einschalten einrichten“ ausgeführt."
            for (i in 0 until 36) {
                Thread.sleep(5000)
                if (i % 3 == 2) runCatching { link.wakePc() }
                if (link.status() != null) { result = "Geklappt: Der PC ist an und Nova läuft."; break }
                if (link.probe() == PcLink.Reach.PC_AN_NOVA_AUS) {
                    result = "Der PC ist an, aber Nova läuft noch nicht (Windows-Anmeldung?)."
                }
            }
            runOnUiThread { out.text = result }
        }
    }

    @SuppressLint("SetTextI18n")
    private fun pair(code: String, manualHost: String) {
        if (code.trim().length != 6) {
            pairInfo.text = "Bitte den 6-stelligen Code vom PC eingeben."
            return
        }
        pairInfo.text = "Suche den PC …"
        thread {
            val msg = try {
                val host = manualHost.trim().ifEmpty { PcLink.discover(this)?.first ?: "" }
                if (host.isEmpty()) {
                    "PC nicht gefunden. Läuft Nova am PC, und sind beide im selben WLAN? Sonst die IP-Adresse des PCs eintragen."
                } else {
                    PcLink(this, prefs).pair(host, code)
                    prefs.living = true
                    "Gekoppelt mit ${prefs.pcName}. Schlüssel und Stimme übernommen."
                }
            } catch (e: HttpException) {
                e.message ?: "Fehler ${e.status}"
            } catch (e: Exception) {
                "Keine Verbindung zum PC (${e.message}). Am PC in Nova unter Einstellungen → Handy „Firewall & Einschalten einrichten“ klicken."
            }
            runOnUiThread {
                pairInfo.text = msg
                refresh()
                if (prefs.paired && NovaService.running) {
                    NovaService.start(this, NovaService.ACTION_SUMMON)
                }
            }
        }
    }
}
