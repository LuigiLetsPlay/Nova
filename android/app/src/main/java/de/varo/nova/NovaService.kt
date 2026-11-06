package de.varo.nova

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.provider.AlarmClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Nova auf dem Handy: lebt als Symbol in der Ecke, hört zu, spricht, und zieht auf Zuruf zum PC um.
 * Läuft als Vordergrund-Dienst, damit Android ihn nicht beendet.
 */
class NovaService : Service() {
    companion object {
        const val ACTION_START = "start"
        const val ACTION_STOP = "stop"
        const val ACTION_SUMMON = "summon"
        const val ACTION_TO_PC = "to_pc"
        private const val CHANNEL = "nova"
        private const val NOTE_ID = 7341

        @Volatile var running = false
        @Volatile var status = "Aus"

        fun start(context: Context, action: String = ACTION_START) {
            context.startForegroundService(Intent(context, NovaService::class.java).setAction(action))
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private lateinit var prefs: Prefs
    private lateinit var voice: Voice
    private lateinit var ear: Ear
    private lateinit var link: PcLink
    private lateinit var bubble: Bubble
    private lateinit var brain: Brain
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    @Volatile private var living = false
    @Volatile private var mood = Mood.IDLE
    @Volatile private var pttActive = false
    @Volatile private var switchAfterReply = false
    private var loopsStarted = false
    private val turn = Mutex()

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        prefs = Prefs(this)
        voice = Voice(this, prefs)
        link = PcLink(this, prefs)
        bubble = Bubble(this, prefs, onTap = ::onTap, onLongPress = {
            startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        })
        ear = Ear { bubble.level(it) }
        brain = Brain(prefs, tools())
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Nova", NotificationManager.IMPORTANCE_LOW)
        )
        val note = notification()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTE_ID, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } else {
            startForeground(NOTE_ID, note)
        }
        wakeLock = (getSystemService(POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nova:leben").apply { acquire() }
        val wifi = applicationContext.getSystemService(WIFI_SERVICE) as WifiManager
        @Suppress("DEPRECATION")
        wifiLock = wifi.createWifiLock(
            if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF,
            "nova:pc",
        ).apply { acquire() }
        running = true
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP -> {
                stopSelf()
                return START_NOT_STICKY
            }
            ACTION_SUMMON -> scope.launch { summon() }
            ACTION_TO_PC -> scope.launch { turn.withLock { goToPc() } }
        }
        if (!loopsStarted) {
            loopsStarted = true
            if (prefs.living || !prefs.paired) scope.launch { becomeLiving(null) } else goDormant()
            scope.launch { listenLoop() }
            scope.launch { pollLoop() }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        running = false
        status = "Aus"
        scope.cancel()
        bubble.hide()
        voice.release()
        runCatching { wakeLock?.release() }
        runCatching { wifiLock?.release() }
        super.onDestroy()
    }

    // ---------------------------------------------------------------- Anzeige

    private fun setMood(m: Mood) {
        mood = m
        bubble.mood(m)
    }

    private fun notification(): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val b = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_nova)
            .setOngoing(true)
            .setContentIntent(open)
        if (living) {
            b.setContentTitle("Nova ist hier")
            b.setContentText(if (prefs.listenMode == "immer") "Hört auf „${prefs.wakeWord.replaceFirstChar { it.uppercase() }}“" else "Tippe auf das Symbol zum Sprechen")
            if (prefs.paired) b.addAction(action("Zum PC", ACTION_TO_PC, 1))
        } else {
            b.setContentTitle("Nova ist am PC")
            b.setContentText("„Nova switch Handy“ am PC holt ihn her")
            b.addAction(action("Hierher holen", ACTION_SUMMON, 2))
        }
        b.addAction(action("Beenden", ACTION_STOP, 3))
        return b.build()
    }

    private fun action(title: String, act: String, code: Int) = Notification.Action.Builder(
        null, title,
        PendingIntent.getService(this, code, Intent(this, NovaService::class.java).setAction(act), PendingIntent.FLAG_IMMUTABLE),
    ).build()

    private fun refreshNotification() {
        status = if (living) "Lebt hier auf dem Handy" else "Lebt gerade am PC"
        getSystemService(NotificationManager::class.java).notify(NOTE_ID, notification())
    }

    // ---------------------------------------------------------------- Wohnort

    private suspend fun becomeLiving(greeting: String?) {
        living = true
        prefs.living = true
        prefs.since = System.currentTimeMillis()
        bubble.show()
        refreshNotification()
        if (prefs.paired) withContext(Dispatchers.IO) { runCatching { loadPcKnowledge() } }
        brain.reset()
        if (greeting != null) speak(greeting)
    }

    private fun goDormant() {
        living = false
        prefs.living = false
        prefs.since = System.currentTimeMillis()
        pttActive = false
        voice.stop()
        bubble.hide()
        setMood(Mood.IDLE)
        refreshNotification()
    }

    private fun loadPcKnowledge() {
        val k = link.context()
        val sb = StringBuilder(k.optString("wissen"))
        k.optString("fokus").takeIf { it.isNotBlank() && it != "null" }?.let { sb.append("\nAktueller Fokus: $it") }
        val v = k.optJSONArray("verlauf")
        if (v != null && v.length() > 0) {
            sb.append("\n\nZuletzt am PC besprochen:")
            for (i in 0 until v.length()) {
                val t = v.getJSONObject(i)
                sb.append("\n${t.optString("rolle")}: ${t.optString("text").take(300)}")
            }
        }
        prefs.pcKnowledge = sb.toString()
    }

    /** Vom Handy aus herholen (Benachrichtigung / App). */
    private suspend fun summon() {
        if (living) return
        withContext(Dispatchers.IO) { runCatching { link.switchTo("handy") } }
        becomeLiving("Bin da.")
    }

    /** „Nova switch PC“: PC notfalls aufwecken, Gespräch mitnehmen, hier verschwinden. */
    private suspend fun goToPc() {
        if (!prefs.paired) {
            speak("Ich bin noch nicht mit deinem PC gekoppelt. Öffne die Nova-App und gib den Code vom PC ein.")
            return
        }
        setMood(Mood.THINKING)
        var st = withContext(Dispatchers.IO) { link.status() }
        if (st == null) {
            when (withContext(Dispatchers.IO) { link.probe() }) {
                PcLink.Reach.PC_AN_NOVA_AUS -> {
                    speak("Dein PC ist an, aber Nova läuft dort gerade nicht. Starte Nova einmal am PC, danach startet er immer mit Windows.")
                    return
                }
                else -> {}
            }
            if (prefs.pcMac.isEmpty()) {
                speak("Der PC antwortet nicht, und ich kenne seine MAC-Adresse nicht, um ihn zu wecken.")
                return
            }
            speak("Der PC ist aus. Ich weck ihn auf, das dauert etwa eine Minute.")
            setMood(Mood.THINKING)
            st = wakePcAndWait()
            if (st == null) return
        }
        val ok = withContext(Dispatchers.IO) { runCatching { link.switchTo("pc", brain.recentTranscript()) }.isSuccess }
        if (!ok) {
            speak("Ich komme nicht zum PC durch. Ich bleibe hier.")
            return
        }
        speak("Bis gleich am PC.")
        goDormant()
    }

    /**
     * Weckt den PC und wartet bis zu vier Minuten, bis Nova dort antwortet. Sagt selbst, woran es hängt,
     * und gibt null zurück, wenn es nicht klappt.
     */
    private suspend fun wakePcAndWait(): PcLink.Status? {
        var pcOnSince = 0L
        var toldLogin = false
        for (i in 0 until 48) {
            if (i % 3 == 0) withContext(Dispatchers.IO) { runCatching { link.wakePc() } }
            delay(5000)
            withContext(Dispatchers.IO) { link.status() }?.let { return it }
            if (withContext(Dispatchers.IO) { link.probe() } == PcLink.Reach.PC_AN_NOVA_AUS) {
                if (pcOnSince == 0L) pcOnSince = System.currentTimeMillis()
                if (!toldLogin && System.currentTimeMillis() - pcOnSince > 45_000) {
                    toldLogin = true
                    speak("Der PC ist an, aber Nova ist dort noch nicht gestartet. Falls Windows auf deine Anmeldung wartet, melde dich kurz an.")
                    setMood(Mood.THINKING)
                }
            }
        }
        speak(
            if (pcOnSince > 0) "Der PC ist an, aber Nova startet dort nicht. Öffne Nova bitte einmal von Hand."
            else "Der PC reagiert nicht aufs Einschalten. Wake-on-LAN muss im BIOS an sein, und der PC sollte per Kabel im Netz hängen. In der App unter PC einschalten kannst du es testen."
        )
        return null
    }

    private fun onWifi(): Boolean {
        val cm = getSystemService(ConnectivityManager::class.java)
        val caps = cm.getNetworkCapabilities(cm.activeNetwork) ?: return false
        return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
    }

    /** Fragt den PC regelmäßig, wo Nova leben soll, und holt Erinnerungen vom PC ab. */
    private suspend fun pollLoop() {
        var unreachableSince = 0L
        while (scope.isActive) {
            delay(if (living) 5000 else 4000)
            if (!prefs.paired) continue
            val st = withContext(Dispatchers.IO) { link.status() }
            if (st == null) {
                if (unreachableSince == 0L) unreachableSince = System.currentTimeMillis()
                // PC aus, Handy aber zu Hause im WLAN: Nova soll nicht nirgends sein.
                if (!living && onWifi() && System.currentTimeMillis() - unreachableSince > 120_000) {
                    turn.withLock { becomeLiving("Dein PC ist aus, ich bin jetzt bei dir auf dem Handy.") }
                }
                continue
            }
            unreachableSince = 0L
            if (living) {
                if (st.ort == "pc") {
                    // Wer zuletzt benutzt wurde, gewinnt
                    if (st.since > prefs.since) goDormant()
                    else withContext(Dispatchers.IO) { runCatching { link.switchTo("handy") } }
                }
                for (n in st.notices) scope.launch { turn.withLock { if (living) speak(n) } }
            } else if (st.ort == "handy") {
                turn.withLock { becomeLiving("Bin da.") }
            }
        }
    }

    // ---------------------------------------------------------------- Zuhören und Sprechen

    private suspend fun speak(text: String) {
        if (text.isBlank()) return
        setMood(Mood.SPEAKING)
        bubble.say(text)
        try {
            voice.speak(text)
        } finally {
            setMood(Mood.IDLE)
        }
    }

    /** Einmal zuhören (nach Tippen oder bei einer Rückfrage). */
    private suspend fun listenOnce(waitMs: Long): String? {
        pttActive = true
        setMood(Mood.LISTENING)
        return try {
            val wav = ear.record(waitMs) { !pttActive || !living } ?: return null
            setMood(Mood.THINKING)
            withContext(Dispatchers.IO) { voice.transcribe(wav) }.takeIf { it.isNotBlank() }
        } catch (e: Exception) {
            bubble.say("Spracherkennung: ${e.message}")
            null
        } finally {
            pttActive = false
            setMood(Mood.IDLE)
        }
    }

    private fun onTap() {
        when {
            mood == Mood.SPEAKING -> voice.stop()
            pttActive -> pttActive = false
            mood == Mood.IDLE -> scope.launch {
                val text = listenOnce(8000)
                if (text != null) turn.withLock { handle(text) }
            }
        }
    }

    private suspend fun listenLoop() {
        while (scope.isActive) {
            if (!living || mood != Mood.IDLE || pttActive || prefs.listenMode != "immer" || turn.isLocked) {
                delay(250)
                continue
            }
            try {
                val wav = ear.record(Long.MAX_VALUE) {
                    !living || mood != Mood.IDLE || pttActive || prefs.listenMode != "immer" || turn.isLocked
                } ?: continue
                val heard = withContext(Dispatchers.IO) { voice.transcribe(wav) }
                var command = Words.splitWake(heard, prefs.wakeWord) ?: continue
                turn.withLock {
                    if (command.isBlank()) {
                        speak("Ja, Sir?")
                        command = listenOnce(6000) ?: return@withLock
                    }
                    handle(command)
                }
            } catch (e: Exception) {
                bubble.say("Spracherkennung: ${e.message}")
                delay(3000)
            }
        }
    }

    /** Ein Satz von ihm. Läuft unter `turn`. */
    private suspend fun handle(text: String, depth: Int = 0) {
        if (!living) return
        prefs.since = System.currentTimeMillis()
        when (Words.switchCommand(text)) {
            Words.Target.PC -> return goToPc()
            Words.Target.HANDY -> return speak("Ich bin doch schon hier.")
            null -> {}
        }
        bubble.say("„$text“", 3000)
        setMood(Mood.THINKING)
        val reply = withContext(Dispatchers.IO) { brain.ask(text) }
        speak(reply)
        if (switchAfterReply) {
            switchAfterReply = false
            return goToPc()
        }
        // Rückfrage? Dann kurz ohne Weckwort weiterhören.
        if (reply.trim().endsWith("?") && depth < 3) {
            listenOnce(6000)?.let { handle(it, depth + 1) }
        }
    }

    // ---------------------------------------------------------------- Werkzeuge

    private fun p(type: String, desc: String) = JSONObject().put("type", type).put("description", desc)

    private fun tools(): List<Tool> = listOf(
        Tool("pc_einschalten", "Schaltet seinen PC per Wake-on-LAN ein.", JSONObject(), emptyList()) {
            if (withContext(Dispatchers.IO) { link.status() } != null) return@Tool "Der PC ist schon an, Nova läuft dort."
            if (withContext(Dispatchers.IO) { link.probe() } == PcLink.Reach.PC_AN_NOVA_AUS) {
                return@Tool "Der PC ist schon an, nur Nova läuft dort nicht (er muss Nova am PC starten)."
            }
            if (prefs.pcMac.isEmpty()) return@Tool "Ich kenne die MAC-Adresse des PCs nicht (erst koppeln)."
            withContext(Dispatchers.IO) { link.wakePc() }
            scope.launch {
                val st = wakePcAndWait()
                if (st != null) turn.withLock { if (living) speak("Der PC ist jetzt an.") }
            }
            "Aufwach-Signal gesendet. Der PC braucht etwa eine Minute; ob es geklappt hat, sagst du automatisch, du musst nicht nachfragen."
        },
        Tool(
            "am_pc", "Gibt Nova am PC einen Auftrag (dort mit allen PC-Werkzeugen: Programme, Discord, Bildschirm, Kalender).",
            JSONObject().put("auftrag", p("string", "Was am PC passieren soll, klar formuliert")), listOf("auftrag"),
        ) { args ->
            if (!prefs.paired) return@Tool "Nicht mit dem PC gekoppelt."
            withContext(Dispatchers.IO) {
                try {
                    link.task(args.optString("auftrag"))
                } catch (e: HttpException) {
                    "Fehler vom PC: ${e.message}"
                } catch (e: Exception) {
                    "Der PC ist nicht erreichbar (vermutlich aus). Mit pc_einschalten kannst du ihn wecken."
                }
            }
        },
        Tool("zum_pc_wechseln", "Zieht nach dieser Antwort auf den PC um (wie „Nova switch PC“).", JSONObject(), emptyList()) {
            switchAfterReply = true
            "Wechsel passiert direkt nach deiner Antwort. Sag nur kurz Tschüss."
        },
        Tool(
            "wecker_stellen", "Stellt einen Wecker auf dem Handy.",
            JSONObject().put("stunde", p("integer", "0-23")).put("minute", p("integer", "0-59")).put("text", p("string", "Beschriftung")),
            listOf("stunde", "minute"),
        ) { a ->
            startActivity(
                Intent(AlarmClock.ACTION_SET_ALARM).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    .putExtra(AlarmClock.EXTRA_HOUR, a.optInt("stunde")).putExtra(AlarmClock.EXTRA_MINUTES, a.optInt("minute"))
                    .putExtra(AlarmClock.EXTRA_MESSAGE, a.optString("text", "Nova")).putExtra(AlarmClock.EXTRA_SKIP_UI, true)
            )
            "Wecker gestellt."
        },
        Tool(
            "timer_stellen", "Stellt einen Timer auf dem Handy.",
            JSONObject().put("sekunden", p("integer", "Dauer in Sekunden")).put("text", p("string", "Beschriftung")),
            listOf("sekunden"),
        ) { a ->
            startActivity(
                Intent(AlarmClock.ACTION_SET_TIMER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    .putExtra(AlarmClock.EXTRA_LENGTH, a.optInt("sekunden")).putExtra(AlarmClock.EXTRA_MESSAGE, a.optString("text", "Nova"))
                    .putExtra(AlarmClock.EXTRA_SKIP_UI, true)
            )
            "Timer läuft."
        },
        Tool(
            "app_oeffnen", "Öffnet eine App auf dem Handy.",
            JSONObject().put("name", p("string", "Name der App, z. B. Spotify")), listOf("name"),
        ) { a ->
            val want = a.optString("name").lowercase().trim()
            val pm = packageManager
            val apps = pm.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)
            val hit = apps.minByOrNull { info ->
                val label = info.loadLabel(pm).toString().lowercase()
                when {
                    label == want -> 0
                    label.startsWith(want) -> 1
                    label.contains(want) -> 2
                    else -> 99
                }
            }?.takeIf { it.loadLabel(pm).toString().lowercase().contains(want) }
                ?: return@Tool "Keine App namens „$want“ gefunden."
            pm.getLaunchIntentForPackage(hit.activityInfo.packageName)?.let {
                startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            "Geöffnet: ${hit.loadLabel(pm)}"
        },
        Tool(
            "fakt_merken", "Merkt sich dauerhaft etwas über ihn.",
            JSONObject().put("fakt", p("string", "Der Fakt in einem Satz")), listOf("fakt"),
        ) { a ->
            prefs.facts = prefs.facts + a.optString("fakt")
            "Gemerkt."
        },
    )
}
