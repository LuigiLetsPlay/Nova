package de.varo.nova

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/**
 * Echtzeit-Gespräch auf dem Handy: Mikrofon und Lautsprecher hängen direkt an Gemini Live (kostenloser Google-Schlüssel).
 * (Aus der App 0.55.0 wiederhergestellt, der Quelltext war verloren.)
 */
class Live(
    private val scope: CoroutineScope,
    private val key: String,
    private val anweisung: String,
    private val auftrag: suspend (String) -> String,
    private val onText: (String, String) -> Unit,
    private val onSpricht: (Boolean) -> Unit,
    private val onEnde: (String) -> Unit,
) {
    companion object {
        const val STILL_MS = 180_000L
        const val URL = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key="
        /** Modell, mit Stimme Charon, mit Google-Suche: Der Reihe nach, bis Google eins annimmt */
        val VERSUCHE = listOf(
            Triple("gemini-3.1-flash-live-preview", true, true),
            Triple("gemini-3.1-flash-live-preview", false, false),
            Triple("gemini-3.8-live", true, false),
            Triple("gemini-2.5-flash-native-audio-preview-12-2025", false, false),
        )
        var versuchGemerkt = 0
        val AN = Regex("(echtzeit|live)[- ]?(modus|gespräch|gespraech|reden)|lass uns (mal )?(live|richtig|in echtzeit|flüssig) (reden|quatschen|sprechen)|(sprich|rede) (live|in echtzeit) mit mir", RegexOption.IGNORE_CASE)
        val AUS = Regex("(echtzeit|live)[- ]?(modus|gespräch|gespraech)?\\s*(aus|beenden|stopp|stop|ende)\\b|beende?\\s+(den\\s+|das\\s+)?(echtzeit|live)", RegexOption.IGNORE_CASE)
    }

    @Volatile var aktiv = false
        private set
    @Volatile var zuletzt = System.currentTimeMillis()
        private set
    @Volatile private var verbunden = false
    @Volatile private var spricht = false
    @Volatile private var ws: WebSocket? = null
    @Volatile private var handle: String? = null
    @Volatile private var versuch = versuchGemerkt
    private var begruesst = false
    private var track: AudioTrack? = null
    private val client = OkHttpClient.Builder().readTimeout(0, TimeUnit.MILLISECONDS).pingInterval(20, TimeUnit.SECONDS).build()
    private val raus = LinkedBlockingQueue<ByteArray>()
    private var du = StringBuilder()
    private var nova = StringBuilder()

    fun start() {
        if (aktiv) return
        aktiv = true
        zuletzt = System.currentTimeMillis()
        startTrack()
        verbinden()
        Thread({ mikrofon() }, "nova-live-mic").start()
        Thread({ lautsprecher() }, "nova-live-out").start()
    }

    fun stop(satz: String = "") {
        if (!aktiv) return
        aktiv = false
        runCatching { ws?.close(1000, "aus") }
        ws = null
        raus.clear()
        raus.offer(ByteArray(0))
        runCatching { track?.pause(); track?.flush(); track?.release() }
        track = null
        onSpricht(false)
        onEnde(satz)
    }

    private fun startTrack() {
        track = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(AudioFormat.Builder().setSampleRate(24_000).setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT).build())
            .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(24_000, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT), 24_000))
            .setTransferMode(AudioTrack.MODE_STREAM).build().also { it.play() }
    }

    private fun verbinden() {
        verbunden = false
        var fertig = false
        ws = client.newWebSocket(Request.Builder().url(URL + key).build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { webSocket.send(setup().toString()) }
            override fun onMessage(webSocket: WebSocket, text: String) { if (webSocket === ws) nachricht(text) { fertig = true } }
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) { if (webSocket === ws) nachricht(bytes.utf8()) { fertig = true } }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = zu(webSocket, fertig, reason)
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = zu(webSocket, fertig, t.message ?: "")
        })
    }

    private fun zu(w: WebSocket, fertig: Boolean, grund: String) {
        if (w !== ws || !aktiv) return
        if (fertig) return verbinden()
        if (versuch < VERSUCHE.size - 1) { versuch++; return verbinden() }
        versuchGemerkt = 0
        stop("Google hat den Echtzeit-Modus abgelehnt" + (if (grund.isBlank()) "" else " (${grund.take(120)})") + ". Ist der Google-Schlüssel richtig?")
    }

    private fun setup(): JSONObject {
        val (modell, stimme, suche) = VERSUCHE[versuch]
        val gen = JSONObject().put("responseModalities", JSONArray().put("AUDIO"))
        if (stimme) gen.put("speechConfig", JSONObject().put("voiceConfig", JSONObject().put("prebuiltVoiceConfig", JSONObject().put("voiceName", "Charon"))))
        fun objekt() = JSONObject().put("type", "OBJECT")
        val tools = JSONArray().put(JSONObject().put("functionDeclarations", JSONArray()
            .put(JSONObject().put("name", "nova_auftrag")
                .put("description", "Lässt Nova etwas tun oder nachschauen (Apps, Musik, Nachrichten, Wetter, Gedächtnis, Termine, PC …). Gibt das Ergebnis als Text zurück.")
                .put("parameters", objekt().put("properties", JSONObject().put("auftrag", JSONObject().put("type", "STRING").put("description", "Sein Wunsch als ganzer Satz")))
                    .put("required", JSONArray().put("auftrag"))))
            .put(JSONObject().put("name", "echtzeit_beenden").put("description", "Beendet den Echtzeit-Modus.")
                .put("parameters", objekt().put("properties", JSONObject())))))
        if (suche) tools.put(JSONObject().put("googleSearch", JSONObject()))
        return JSONObject().put("setup", JSONObject()
            .put("model", "models/$modell")
            .put("generationConfig", gen)
            .put("systemInstruction", JSONObject().put("parts", JSONArray().put(JSONObject().put("text", anweisung))))
            .put("tools", tools)
            .put("inputAudioTranscription", JSONObject())
            .put("outputAudioTranscription", JSONObject())
            .put("contextWindowCompression", JSONObject().put("slidingWindow", JSONObject()))
            .put("sessionResumption", handle?.let { JSONObject().put("handle", it) } ?: JSONObject()))
    }

    private fun nachricht(text: String, setupFertig: () -> Unit) {
        val m = runCatching { JSONObject(text) }.getOrNull() ?: return
        if (m.has("setupComplete")) {
            setupFertig()
            verbunden = true
            versuchGemerkt = versuch
            if (begruesst) return
            begruesst = true
            ws?.send(JSONObject().put("realtimeInput", JSONObject().put("text", "(Der Echtzeit-Modus ist gerade angegangen. Sag kurz Hallo, ein Satz.)")).toString())
            return
        }
        m.optJSONObject("sessionResumptionUpdate")?.optString("newHandle")?.takeIf { it.isNotEmpty() }?.let { handle = it }
        if (m.has("goAway")) { runCatching { ws?.close(1000, "neu") }; return }
        m.optJSONObject("toolCall")?.optJSONArray("functionCalls")?.let { return werkzeuge(it) }
        val c = m.optJSONObject("serverContent") ?: return
        if (c.optBoolean("interrupted")) still()
        c.optJSONObject("inputTranscription")?.optString("text")?.takeIf { it.isNotEmpty() }?.let {
            zuletzt = System.currentTimeMillis()
            du.append(it)
            onText(du.toString().trim(), "")
            if (AUS.containsMatchIn(du)) { scope.launch(Dispatchers.Main) { stop("Okay, Echtzeit-Modus aus.") }; return }
        }
        c.optJSONObject("outputTranscription")?.optString("text")?.takeIf { it.isNotEmpty() }?.let {
            nova.append(it)
            onText("", nova.toString().replace(Regex("\\s+"), " ").trim())
        }
        c.optJSONObject("modelTurn")?.optJSONArray("parts")?.let { parts ->
            for (i in 0 until parts.length()) {
                val d = parts.optJSONObject(i)?.optJSONObject("inlineData") ?: continue
                if (!d.optString("mimeType", "audio").contains("audio")) continue
                raus.offer(Base64.decode(d.optString("data"), Base64.DEFAULT))
                zuletzt = System.currentTimeMillis()
            }
        }
        if (c.optBoolean("turnComplete")) { du = StringBuilder(); nova = StringBuilder() }
    }

    private fun werkzeuge(calls: JSONArray) {
        scope.launch {
            val out = JSONArray()
            for (i in 0 until calls.length()) {
                val c = calls.optJSONObject(i) ?: continue
                val name = c.optString("name")
                val ergebnis = if (name == "echtzeit_beenden") {
                    scope.launch { delay(2500); stop("") }
                    "beendet"
                } else runCatching { auftrag(c.optJSONObject("args")?.optString("auftrag") ?: "") }.getOrElse { "Fehler: ${it.message}" }
                out.put(JSONObject().put("name", name).put("id", c.optString("id")).put("response", JSONObject().put("result", ergebnis.take(3000))))
            }
            ws?.send(JSONObject().put("toolResponse", JSONObject().put("functionResponses", out)).toString())
        }
    }

    private fun still() {
        raus.clear()
        runCatching { track?.pause(); track?.flush(); track?.play() }
        if (spricht) { spricht = false; onSpricht(false) }
    }

    private fun lautsprecher() {
        while (aktiv) {
            val b = raus.poll(250, TimeUnit.MILLISECONDS)
            if (b == null) {
                if (spricht) { spricht = false; onSpricht(false) }
                continue
            }
            if (b.isEmpty()) return
            if (!spricht) { spricht = true; onSpricht(true) }
            runCatching { track?.write(b, 0, b.size) }
        }
    }

    @android.annotation.SuppressLint("MissingPermission")
    private fun mikrofon() {
        val min = AudioRecord.getMinBufferSize(Ear.RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val rec = runCatching {
            AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, Ear.RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(min, 6400))
        }.getOrNull()
        if (rec == null || rec.state != AudioRecord.STATE_INITIALIZED) {
            rec?.release()
            scope.launch(Dispatchers.Main) { stop("Ich komme nicht ans Mikrofon.") }
            return
        }
        val echo = if (AcousticEchoCanceler.isAvailable()) runCatching { AcousticEchoCanceler.create(rec.audioSessionId)?.apply { enabled = true } }.getOrNull() else null
        val buf = ByteArray(3200)
        try {
            rec.startRecording()
            while (aktiv) {
                val n = rec.read(buf, 0, buf.size)
                if (n <= 0 || !verbunden) continue
                val b64 = Base64.encodeToString(buf, 0, n, Base64.NO_WRAP)
                ws?.send("{\"realtimeInput\":{\"audio\":{\"data\":\"$b64\",\"mimeType\":\"audio/pcm;rate=16000\"}}}")
                if (System.currentTimeMillis() - zuletzt > STILL_MS) {
                    scope.launch(Dispatchers.Main) { stop("Echtzeit-Modus aus, du warst eine Weile still.") }
                    break
                }
            }
        } finally {
            runCatching { rec.stop() }
            echo?.release()
            rec.release()
        }
    }
}
