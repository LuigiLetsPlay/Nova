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
import android.widget.SeekBar
import android.widget.Switch
import android.widget.TextView
import kotlinx.coroutines.runBlocking
import kotlin.concurrent.thread

/** Einrichtung: Berechtigungen, Koppeln mit dem PC, Schlüssel, Nova starten. */
class MainActivity : Activity() {
    private lateinit var prefs: Prefs
    private lateinit var status: TextView
    private lateinit var permInfo: TextView
    private lateinit var pairInfo: TextView
    private lateinit var startBtn: Button
    private var voice: Voice? = null
    @Volatile private var enrolling = false

    private fun reloadService() {
        if (NovaService.running) NovaService.start(this, NovaService.ACTION_RELOAD)
    }

    @SuppressLint("UseSwitchCompatOrMaterialCode")
    private fun switch(s: String, on: Boolean, change: (Boolean) -> Unit) = Switch(this).apply {
        text = s; setTextColor(Color.rgb(230, 237, 243)); textSize = 15f
        isChecked = on
        setPadding(0, dp(8f), 0, dp(8f))
        setOnCheckedChangeListener { _, v -> change(v); reloadService() }
    }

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

        // Einstellungen als aufklappbare Gruppen: nur die Überschriften sind sichtbar, Tippen klappt auf
        var box: LinearLayout = col
        fun section(title: String, info: String) {
            val content = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; visibility = android.view.View.GONE; setPadding(dp(6f), 0, 0, dp(10f)) }
            val head = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(14f), dp(12f), dp(14f), dp(12f))
                background = android.graphics.drawable.GradientDrawable().apply { cornerRadius = dp(12f).toFloat(); setColor(Color.rgb(13, 17, 23)) }
                layoutParams = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(10f) }
            }
            val t = text("▸  $title", 16f, bold = true)
            head.addView(t)
            head.addView(text(info, 12.5f, Color.rgb(110, 118, 129)))
            head.setOnClickListener {
                val open = content.visibility != android.view.View.VISIBLE
                content.visibility = if (open) android.view.View.VISIBLE else android.view.View.GONE
                t.text = (if (open) "▾  " else "▸  ") + title
            }
            col.addView(head)
            col.addView(content)
            box = content
        }

        section("🔐  Berechtigungen", "Mikrofon, Symbol, Benachrichtigungen")
        permInfo = text("", 14f, Color.rgb(139, 148, 158))
        box.addView(permInfo)
        box.addView(button("Berechtigungen erteilen") { askPermissions() })

        section("💻  Mit dem PC koppeln", "Verbindung testen, PC einschalten")
        box.addView(text("Einfach: Handy und PC im selben WLAN, Nova am PC läuft. „Automatisch koppeln“ tippen und am PC auf „Erlauben“ klicken (oder „ja“ sagen). Danach findet Nova den PC auch unterwegs übers Internet.", 14f, Color.rgb(139, 148, 158)))
        box.addView(button("Automatisch koppeln (ohne Code)", primary = true) { pairAuto() })
        box.addView(text("Oder mit Code: Am PC zu Nova sagen „Verbinde mein Handy“ und den Code hier eingeben.", 13f, Color.rgb(110, 118, 129)))
        val code = field("Code vom PC (6 Ziffern)", number = true)
        val host = field("IP-Adresse des PCs (leer = automatisch suchen)", prefs.pcHost)
        box.addView(code); col.addView(host)
        pairInfo = text("", 14f, Color.rgb(139, 148, 158))
        box.addView(button("Koppeln") { pair(code.text.toString(), host.text.toString()) })
        box.addView(pairInfo)

        val diag = text("", 14f, Color.rgb(139, 148, 158))
        box.addView(button("Verbindung zum PC testen") { testPc(diag) })
        box.addView(button("PC einschalten (Test)") { wakeTest(diag) })
        box.addView(diag)

        section("👂  Zuhören", "Immer zuhören, Bildschirm aus, Empfindlichkeit")
        box.addView(switch("Immer zuhören (auf „Nova“). Aus = nur nach Tippen aufs Symbol.", prefs.listenMode == "immer") {
            prefs.listenMode = if (it) "immer" else "tippen"
        })
        box.addView(switch("Auch bei ausgeschaltetem Bildschirm zuhören (aus = spart Akku)", prefs.listenScreenOff) {
            prefs.listenScreenOff = it
        })
        box.addView(switch("Mit zweimal Schnipsen wecken (zusätzlich zum Weckwort)", prefs.snapWake) {
            prefs.snapWake = it; reloadService()
        })
        val sensLabel = text("", 14f, Color.rgb(139, 148, 158))
        fun sensText(v: Int) = "Empfindlichkeit: $v von 5 " + when (v) {
            1 -> "(nur laut und nah)"; 2 -> "(eher unempfindlich)"; 4 -> "(empfindlich)"; 5 -> "(sehr empfindlich, auch leise)"; else -> "(normal)"
        }
        sensLabel.text = sensText(prefs.sensitivity)
        box.addView(sensLabel)
        box.addView(SeekBar(this).apply {
            max = 4; progress = prefs.sensitivity - 1
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(sb: SeekBar?, p: Int, user: Boolean) { sensLabel.text = sensText(p + 1) }
                override fun onStartTrackingTouch(sb: SeekBar?) {}
                override fun onStopTrackingTouch(sb: SeekBar?) { prefs.sensitivity = progress + 1; reloadService() }
            })
        })

        section("🎙  Nur meine Stimme", "Stimme einlernen, Stimmschloss")
        box.addView(text("Nova lernt deine Stimme mit fünf kurzen Sätzen und reagiert danach nur noch auf dich. Das ist ein Komfort-Schutz, kein Passwort: eine sehr ähnliche Stimme kann durchrutschen.", 14f, Color.rgb(139, 148, 158)))
        val enrollInfo = text(if (prefs.voicePrint.isNotEmpty()) "Deine Stimme ist eingelernt." else "Noch nicht eingelernt.", 14f, Color.rgb(139, 148, 158))
        lateinit var lockSwitch: Switch
        box.addView(button("Stimme einlernen") { enroll(enrollInfo) { lockSwitch.isEnabled = true; lockSwitch.isChecked = true } })
        box.addView(enrollInfo)
        lockSwitch = switch("Nur auf meine Stimme hören", prefs.voiceLock && prefs.voicePrint.isNotEmpty()) { prefs.voiceLock = it }
        lockSwitch.isEnabled = prefs.voicePrint.isNotEmpty()
        box.addView(lockSwitch)

        section("🔊  Novas Stimme", "ElevenLabs, Google oder Handy-Stimme")
        val voiceInfo = text("", 14f, Color.rgb(139, 148, 158))
        fun voiceText(): String {
            val google = prefs.freiGoogle.isNotEmpty() && prefs.googleStimme != "aus"
            val free = if (google) "die Google-Stimme „${prefs.googleStimme}“ (gleich wie am PC, wählst du am PC aus)"
                else "die Handy-Stimme ${prefs.androidVoice.ifEmpty { "(beste deutsche)" }}"
            return if (prefs.voiceEngine != "kostenlos") "Zuerst ElevenLabs. Sind die Credits leer: $free." else "Nur kostenlos: $free."
        }
        voiceInfo.text = voiceText()
        box.addView(voiceInfo)
        box.addView(text("Klingt Nova am Handy manchmal nach einer Frau? Das ist die Ersatzstimme des Handys, wenn Google gerade im Limit ist. Tipp unten so oft, bis dir die Stimme gefällt; Nova merkt sich deine Wahl.", 13f, Color.rgb(110, 118, 129)))
        box.addView(button("Ersatzstimme wechseln und probehören") {
            val v = voice ?: Voice(this, prefs).also { voice = it }
            val list = v.germanVoices()
            if (list.isEmpty()) { voiceInfo.text = "Noch keine deutsche Stimme bereit, gleich nochmal tippen."; return@button }
            val i = list.indexOfFirst { it.name == prefs.androidVoice }
            prefs.androidVoice = list[(i + 1) % list.size].name
            v.pickVoice()
            voiceInfo.text = voiceText() + " (${(i + 1) % list.size + 1} von ${list.size})"
            thread { runBlocking { v.speak("Hallo ${prefs.userName}, so klinge ich, wenn die anderen Stimmen gerade nicht gehen.", freeOnly = true) } }
            reloadService()
        })
        box.addView(switch("ElevenLabs nutzen, solange Credits da sind", prefs.voiceEngine != "kostenlos") {
            prefs.voiceEngine = if (it) "elevenlabs" else "kostenlos"
            prefs.elevenPauseUntil = 0
            voiceInfo.text = voiceText()
        })

        section("💬  Nachrichten & Handy steuern", "WhatsApp, Discord, Apps bedienen")
        box.addView(text("Damit Nova WhatsApp, Discord, Telegram & Co. vorlesen und darauf antworten kann (wie eine Smartwatch), braucht er Zugriff auf Benachrichtigungen. Für neue WhatsApps an jemanden braucht er deine Kontakte.", 14f, Color.rgb(139, 148, 158)))
        box.addView(button("Zugriff auf Benachrichtigungen") {
            startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
        })
        box.addView(button("Kontakte erlauben") { requestPermissions(arrayOf(Manifest.permission.READ_CONTACTS), 2) })
        // Handy-Steuerung
        box.addView(text("Handy steuern: Nova liest, wer dir schreibt, öffnet Apps und den Kalender, tippt und wischt für dich und schickt Nachrichten, aber nur, wenn du es sagst.", 14f, Color.rgb(139, 148, 158)))
        box.addView(button("Handy steuern erlauben", primary = true) { Freigabe.ask(this) })

        section("🕶  Brille", "Nova auf der Meta-Brille nutzt dieses Handy")
        box.addView(text("Mit dem Handy in der Tasche kann Nova auf der Brille Nachrichten, Gedächtnis, Kalender, Listen und Musik, auch wenn der PC aus ist.", 14f, Color.rgb(139, 148, 158)))
        val brilleInfo = text(if (prefs.brilleToken.isNotEmpty()) "✓ Mit der Brille verbunden." else "Noch nicht verbunden. Kommt von selbst vom PC (ab Nova 0.67.10), oder füg hier den Brillen-Link ein.", 14f, Color.rgb(139, 148, 158))
        box.addView(brilleInfo)
        val brilleLink = field("Brillen-Link (aus Nova am PC oder der Meta-AI-App)", secret = true)
        box.addView(brilleLink)
        box.addView(button("Verbinden") {
            val t = BrilleKrypto.ausLink(brilleLink.text.toString())
            if (t == null) brilleInfo.text = "In diesem Text steckt kein Brillen-Schlüssel. Er muss „#k=“ enthalten."
            else {
                prefs.brilleToken = t
                brilleLink.setText("")
                brilleInfo.text = if (NovaService.running) "✓ Gespeichert. Öffne Nova auf der Brille." else "✓ Gespeichert. Starte jetzt Nova oben."
                reloadService()
            }
        })

        section("🔑  Schlüssel", "kommen automatisch vom PC")
        box.addView(text("Die Schlüssel trägst du am PC ein, das Handy bekommt sie automatisch. ✓ = gespeichert.", 13f, Color.rgb(110, 118, 129)))
        val keyList = text("", 14f, Color.rgb(139, 148, 158))
        fun keyLine(name: String, has: Boolean) = (if (has) "✓  " else "–  ") + name + (if (has) "" else " (fehlt)")
        fun keyText() = listOf(
            keyLine("Google AI Studio (freie KI + Stimme)", prefs.freiGoogle.isNotEmpty()),
            keyLine("Groq (freie KI + Spracherkennung)", prefs.freiGroq.isNotEmpty()),
            keyLine("OpenRouter (freie KI)", prefs.freiOpenrouter.isNotEmpty()),
            keyLine("ElevenLabs (Stimme)", prefs.elevenKey.isNotEmpty()),
            keyLine("Azure (Spracherkennung)", prefs.azureKey.isNotEmpty()),
            keyLine("Claude API (nur nach deinem Ja)", prefs.anthropicKey.isNotEmpty()),
        ).joinToString("\n")
        keyList.text = keyText()
        box.addView(keyList)
        box.addView(text("Von Hand eintragen (nur falls nötig):", 13f, Color.rgb(110, 118, 129)))
        val anth = field(if (prefs.anthropicKey.isNotEmpty()) "Claude-Schlüssel gespeichert" else "Claude API-Schlüssel", secret = true)
        val eleven = field(if (prefs.elevenKey.isNotEmpty()) "ElevenLabs-Schlüssel gespeichert" else "ElevenLabs API-Schlüssel", secret = true)
        val mac = field("MAC-Adresse des PCs (für Einschalten)", prefs.pcMac)
        box.addView(anth); col.addView(eleven); col.addView(mac)
        box.addView(button("Speichern") {
            if (anth.text.isNotBlank()) prefs.anthropicKey = anth.text.toString()
            if (eleven.text.isNotBlank()) prefs.elevenKey = eleven.text.toString()
            prefs.pcMac = mac.text.toString()
            anth.setText(""); eleven.setText("")
            keyList.text = keyText()
            pairInfo.text = "Gespeichert."
            refresh()
        })

        section("📋  Was macht Nova?", "Protokoll ansehen und kopieren")
        val logView = text("", 12f, Color.rgb(139, 148, 158))
        box.addView(button("Protokoll anzeigen") {
            logView.text = NovaService.log.toList().takeLast(30).reversed().joinToString("\n").ifEmpty {
                if (NovaService.running) "Noch nichts passiert." else "Nova läuft gerade nicht."
            }
        })
        box.addView(button("Protokoll kopieren") {
            val cm = getSystemService(android.content.ClipboardManager::class.java)
            cm.setPrimaryClip(android.content.ClipData.newPlainText("Nova", NovaService.log.joinToString("\n")))
            logView.text = "Kopiert. Schick es Claude, dann sieht man, woran es hängt."
        })
        box.addView(logView)

        col.addView(text("\nTipp: Halte das Symbol gedrückt, um hierher zu kommen. Ziehen verschiebt es in eine andere Ecke.", 13f, Color.rgb(110, 118, 129)))
        setContentView(ScrollView(this).apply { setBackgroundColor(Color.rgb(2, 3, 5)); addView(col) })
    }

    override fun onDestroy() {
        voice?.release()
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        // Einmal alles erlaubt: Nova startet von selbst, ohne Knopf (außer du hast ihn bewusst beendet)
        // Noch nicht gekoppelt: einmal von selbst versuchen (am PC nur „Erlauben“)
        if (!prefs.paired && !autoPairTried && ready()) { autoPairTried = true; pairAuto() }
        if (!NovaService.running && prefs.autostart && !enrolling && ready()) {
            NovaService.start(this)
            status.postDelayed({ refresh() }, 800)
        }
        refresh()
        if (!enrolling) Freigabe.onResume(this) // Handy-Steuerung: einmal fragen, dann Schritt für Schritt
    }

    private fun ready() = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED &&
        Settings.canDrawOverlays(this)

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
        if (!Messages.isEnabled(this)) missing += "Benachrichtigungen lesen (für Nachrichten)"
        if (checkSelfPermission(Manifest.permission.READ_CONTACTS) != PackageManager.PERMISSION_GRANTED) missing += "Kontakte (für WhatsApp)"
        if (!Hand.isEnabled(this)) missing += "Bedienungshilfe (Handy steuern)"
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
        out.text = "Prüfe Heimnetz und Internet …"
        thread {
            val lan = PcLink(this, prefs)
            val own = PcLink.ownIp(this) ?: "kein WLAN"
            val st = lan.status(viaInternet = false)
            val sb = StringBuilder("Handy: $own · PC: ${prefs.pcHost.ifEmpty { "?" }}\n")
            if (st != null) {
                sb.append("Heimnetz: ✓ Nova am PC antwortet. Nova lebt gerade ${if (st.ort == "pc") "am PC" else "auf dem Handy"}.\n")
            } else {
                sb.append("Heimnetz: ✗ ").append(when (lan.probe()) {
                    PcLink.Reach.PC_AN_NOVA_AUS -> "PC ist an, aber Nova läuft dort nicht."
                    PcLink.Reach.NOVA -> "Nova am PC lehnt das Handy ab, bitte neu koppeln."
                    PcLink.Reach.NICHT_ERREICHBAR -> "keine Antwort (PC aus, anderes Netz oder Firewall)."
                }).append("\n")
                if (prefs.relayUrl.isEmpty()) {
                    sb.append("Internet: aus (am PC keine Fernverbindung eingestellt).")
                } else {
                    val relay = RelayClient(prefs) {}
                    relay.start()
                    var waited = 0
                    while (!relay.connected && waited < 8000) { Thread.sleep(250); waited += 250 }
                    val inet = if (relay.connected) PcLink(this, prefs, relay).status(viaInternet = true) else null
                    relay.stop()
                    sb.append(when {
                        inet != null -> "Internet: ✓ Nova am PC antwortet übers Internet. Unterwegs klappt alles außer Einschalten (das geht nur im Heim-WLAN)."
                        !relay.connected -> "Internet: ✗ Die Fernverbindung ist nicht erreichbar."
                        else -> "Internet: ✗ Keine Antwort. Ist der PC an und läuft Nova dort (Version 0.8)?"
                    })
                }
            }
            sb.append("\nMAC fürs Einschalten: ${prefs.pcMac.ifEmpty { "unbekannt" }}")
            runOnUiThread { out.text = sb.toString() }
        }
    }

    /** Fünf Sätze aufnehmen und daraus das Stimmprofil bauen. */
    @SuppressLint("SetTextI18n")
    private fun enroll(info: TextView, done: () -> Unit) {
        if (enrolling) return
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            askPermissions(); return
        }
        enrolling = true
        val wasRunning = NovaService.running
        if (wasRunning) NovaService.start(this, NovaService.ACTION_STOP) // Mikrofon freigeben
        val sentences = listOf(
            "Nova, wie wird das Wetter morgen?",
            "Nova, setz Milch auf meine Einkaufsliste.",
            "Nova, schalte bitte meinen PC ein.",
            "Nova, was steht heute in meinem Kalender?",
            "Nova, erinnere mich in zehn Minuten an die Wäsche.",
            "Spiel mal etwas entspannte Musik.",
            "Was meinst du, soll ich heute noch rausgehen?",
            "Nova, switch PC.",
        )
        thread {
            val samples = ArrayList<DoubleArray>()
            val ear = Ear({})
            ear.sensitivity = prefs.sensitivity
            Thread.sleep(if (wasRunning) 1200 else 200)
            var tries = 0
            while (samples.size < sentences.size && tries < 14) {
                tries++
                val s = sentences[samples.size]
                runOnUiThread { info.text = "Satz ${samples.size + 1} von ${sentences.size}, bitte normal sprechen:\n„$s“" }
                val u = runCatching { runBlocking { ear.record(8000) { isFinishing } } }.getOrNull()
                val f = u?.let { VoicePrint.features(it.pcm) }
                if (f == null) {
                    runOnUiThread { info.text = "Nichts gehört, nochmal:\n„$s“" }
                    Thread.sleep(1200)
                } else samples += f
            }
            val msg = if (samples.size >= 3) {
                prefs.voices().enroll(samples)
                prefs.voiceLock = true
                "Fertig: Nova kennt jetzt deine Stimme und lernt beim Benutzen weiter dazu. Andere dürfen mit Nova plaudern, Befehle nimmt er nur von dir an."
            } else "Hat nicht geklappt, bitte in ruhiger Umgebung nochmal versuchen."
            runOnUiThread {
                info.text = msg
                enrolling = false
                if (samples.size >= 3) done()
                if (wasRunning) NovaService.start(this)
            }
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

    private var pairingAuto = false
    private var autoPairTried = false

    /** Ohne Code koppeln: PC im WLAN suchen, dort fragt Nova ihn. */
    @SuppressLint("SetTextI18n")
    private fun pairAuto() {
        if (pairingAuto) return
        pairingAuto = true
        pairInfo.text = "Suche den PC im WLAN …"
        thread {
            val msg = try {
                val host = PcLink.discover(this, 3000)?.first ?: prefs.pcHost
                if (host.isEmpty()) {
                    "PC nicht gefunden. Läuft Nova am PC, und sind beide im selben WLAN?"
                } else {
                    PcLink(this, prefs).pairAutomatically(host) { s -> runOnUiThread { pairInfo.text = s } }
                    prefs.living = true
                    "Gekoppelt mit ${prefs.pcName}. Schlüssel und Stimme übernommen."
                }
            } catch (e: HttpException) {
                e.message ?: "Fehler ${e.status}"
            } catch (e: Exception) {
                "Keine Verbindung zum PC (${e.message}). Am PC in Nova unter Einstellungen → Handy „Firewall & Einschalten einrichten“ klicken."
            }
            runOnUiThread {
                pairingAuto = false
                pairInfo.text = msg
                refresh()
                if (prefs.paired) NovaService.start(this, if (NovaService.running) NovaService.ACTION_RELOAD else NovaService.ACTION_START)
            }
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
