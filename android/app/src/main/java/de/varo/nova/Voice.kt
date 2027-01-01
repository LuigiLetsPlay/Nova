package de.varo.nova

import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.MediaPlayer
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice as TtsVoice
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.net.URLEncoder
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale
import java.util.UUID

/**
 * Novas Stimme und Ohren.
 * Sprechen: ElevenLabs, solange Credits da sind, sonst die beste deutsche Android-Stimme.
 * Verstehen: kostenlos mit der Spracherkennung des Handys (wenn möglich direkt auf dem Gerät), ElevenLabs nur als Ersatz.
 */
class Voice(private val context: Context, private val prefs: Prefs) {
    private val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var player: MediaPlayer? = null
    private var playing: CompletableDeferred<Unit>? = null
    private var tts: TextToSpeech? = null
    @Volatile private var ttsReady = false

    init {
        tts = TextToSpeech(context) { status ->
            if (status == TextToSpeech.SUCCESS) {
                tts?.language = Locale.GERMANY
                pickVoice()
                ttsReady = true
            }
        }
    }

    /** Deutsche Stimmen des Handys, beste zuerst. */
    fun germanVoices(): List<TtsVoice> {
        val all = runCatching { tts?.voices?.toList() }.getOrNull() ?: return emptyList()
        return all.filter { it.locale.language == "de" && !it.features.contains(TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED) }
            .sortedByDescending { v ->
                v.quality + (if (v.locale.country == "DE") 50 else 0) + (if (!v.isNetworkConnectionRequired) 20 else 0) + (if (isMale(v.name)) 400 else 0)
            }
    }

    /** Nova klingt männlich: Namen wie „de-de-x-deg-local“ sind bei Google die Männerstimme. */
    fun isMale(name: String): Boolean {
        val l = name.lowercase()
        if (l.contains("female") || l.contains("frau")) return false
        return l.contains("-deg-") || l.endsWith("-deg") || l.contains("male") || l.contains("mann")
    }

    fun pickVoice() {
        val engine = tts ?: return
        val voices = germanVoices()
        val chosen = voices.firstOrNull { it.name == prefs.androidVoice } ?: voices.firstOrNull()
        chosen?.let { engine.voice = it }
        engine.setSpeechRate(1.05f)
    }

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
        ).build()

    /** Spricht den Text und kehrt zurück, wenn er fertig ist (oder `stop()` gerufen wurde). */
    suspend fun speak(text: String, freeOnly: Boolean = false) {
        if (text.isBlank()) return
        // ElevenLabs zuerst; sind die Credits leer, die beste kostenlose Stimme (und ElevenLabs erst später wieder probieren)
        val premium = !freeOnly && prefs.voiceEngine != "kostenlos" && prefs.elevenKey.isNotEmpty() && System.currentTimeMillis() > prefs.elevenPauseUntil
        val mp3 = if (premium) withContext(Dispatchers.IO) {
            try {
                elevenTts(text)
            } catch (e: Exception) {
                val credits = e is HttpException && (e.status == 402 || e.status == 429 || e.message?.contains("Credits") == true)
                prefs.elevenPauseUntil = System.currentTimeMillis() + if (credits) 6 * 3600_000L else 120_000L
                null
            }
        } else null
        // Kostenlos und viel natürlicher als die Android-Stimme: Google-Gemini-Stimme mit dem freien Google-Schlüssel
        val wav = if (mp3 == null && prefs.freiGoogle.isNotEmpty() && prefs.googleStimme != "aus" &&
            System.currentTimeMillis() > prefs.googlePauseUntil) withContext(Dispatchers.IO) {
            try {
                geminiTts(text)
            } catch (e: Exception) {
                if (e is HttpException && e.status == 429) prefs.googlePauseUntil = modelPause.values.minOrNull() ?: (System.currentTimeMillis() + 60_000L)
                null
            }
        } else null
        audio.requestAudioFocus(focus)
        try {
            val file = mp3 ?: wav
            if (file != null) playMp3(file) else androidTts(text)
        } finally {
            withContext(NonCancellable) { audio.abandonAudioFocusRequest(focus) }
        }
    }

    fun stop() {
        runCatching { player?.stop() }
        tts?.stop()
        playing?.complete(Unit)
    }

    fun release() {
        stop()
        player?.release()
        tts?.shutdown()
    }

    private fun geminiTts(text: String): File {
        val body = JSONObject()
            .put("contents", JSONArray().put(JSONObject().put("parts", JSONArray().put(JSONObject().put("text", text)))))
            .put("generationConfig", JSONObject()
                .put("responseModalities", JSONArray().put("AUDIO"))
                .put("speechConfig", JSONObject().put("voiceConfig", JSONObject()
                    .put("prebuiltVoiceConfig", JSONObject().put("voiceName", prefs.googleStimme)))))
        var last: Exception = IllegalStateException("Keine Google-Stimme")
        val models = listOfNotNull(geminiModel) + GEMINI_TTS.filter { it != geminiModel }
        var limited = false
        for (m in models) {
            if ((modelPause[m] ?: 0L) > System.currentTimeMillis()) { limited = true; continue }
            val (status, bytes) = Http.request(
                "https://generativelanguage.googleapis.com/v1beta/models/$m:generateContent", "POST",
                mapOf("x-goog-api-key" to prefs.freiGoogle, "Content-Type" to "application/json"),
                body.toString().toByteArray(), timeoutMs = 20_000,
            )
            if (status == 429) {
                // Jedes Modell hat sein eigenes Gratis-Kontingent: merken, wie lange dieses voll ist, und das nächste probieren
                modelPause[m] = System.currentTimeMillis() + retrySecs(String(bytes)) * 1000L
                limited = true
                continue
            }
            if (status == 401 || status == 403) throw HttpException(status, "Google-Stimme: Fehler $status")
            if (status != 200) { last = HttpException(status, String(bytes).take(150)); continue }
            val wav = geminiWav(JSONObject(String(bytes))) ?: continue
            geminiModel = m
            val f = File(context.cacheDir, "nova-${UUID.randomUUID()}.wav")
            f.writeBytes(wav)
            return f
        }
        if (limited) throw HttpException(429, "Google-Stimme: Gratis-Limit erreicht")
        throw last
    }

    private fun elevenTts(text: String): File {
        val voice = URLEncoder.encode(prefs.voiceId, "UTF-8")
        val body = JSONObject().put("text", text).put("model_id", prefs.ttsModel)
        val (status, bytes) = Http.request(
            "https://api.elevenlabs.io/v1/text-to-speech/$voice?output_format=mp3_44100_128",
            "POST",
            mapOf("xi-api-key" to prefs.elevenKey, "Accept" to "audio/mpeg"),
            body.toString().toByteArray(),
            timeoutMs = 20_000,
        )
        if (status != 200) throw HttpException(status, explain(status, String(bytes)))
        val f = File(context.cacheDir, "nova-${UUID.randomUUID()}.mp3")
        f.writeBytes(bytes)
        return f
    }

    private suspend fun playMp3(file: File) {
        val done = CompletableDeferred<Unit>()
        playing = done
        withContext(Dispatchers.Main) {
            val mp = MediaPlayer()
            player?.release()
            player = mp
            mp.setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
            )
            mp.setDataSource(file.absolutePath)
            mp.setOnCompletionListener { done.complete(Unit) }
            mp.setOnErrorListener { _, _, _ -> done.complete(Unit); true }
            mp.prepare()
            mp.start()
        }
        try {
            // Nie für immer warten (manche Handys melden das Ende nicht): Länge der Aufnahme plus etwas Luft
            val len = withContext(Dispatchers.Main) { runCatching { player?.duration ?: 0 }.getOrDefault(0) }
            if (withTimeoutOrNull(maxOf(15_000L, len + 5_000L)) { done.await() } == null) {
                withContext(Dispatchers.Main) { runCatching { player?.stop() } }
            }
        } finally {
            file.delete()
        }
    }

    private suspend fun androidTts(text: String) {
        val engine = tts ?: return
        if (!ttsReady) withTimeoutOrNull(3000) { while (!ttsReady) kotlinx.coroutines.delay(100) }
        if (!ttsReady) return
        val done = CompletableDeferred<Unit>()
        playing = done
        val id = UUID.randomUUID().toString()
        engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            override fun onStart(utteranceId: String?) {}
            override fun onDone(utteranceId: String?) { done.complete(Unit) }
            @Deprecated("alt") override fun onError(utteranceId: String?) { done.complete(Unit) }
            override fun onError(utteranceId: String?, errorCode: Int) { done.complete(Unit) }
        })
        val params = Bundle().apply { putInt(TextToSpeech.Engine.KEY_PARAM_STREAM, AudioManager.STREAM_MUSIC) }
        engine.speak(text, TextToSpeech.QUEUE_FLUSH, params, id)
        withTimeoutOrNull(60_000) { done.await() }
    }

    // ------------------------------------------------------------------ Verstehen

    /** Satz -> Text. Kostenlos über die Spracherkennung des Handys, sonst (oder als Ersatz) ElevenLabs. */
    /** Den PC verstehen lassen (setzt der Dienst, wenn gekoppelt). null = PC nicht erreichbar. */
    var viaPc: (suspend (ByteArray) -> Pair<String, String>)? = null

    /** Fehlt das deutsche Offline-Paket (Fehler 13), die Handy-Erkennung eine Weile überspringen */
    @Volatile private var offlineMissingUntil = 0L
    @Volatile private var downloadAsked = false

    /** Warum zuletzt nichts verstanden wurde (für die Anzeige) */
    @Volatile var lastProblem = ""

    /**
     * Satz -> Text. Reihenfolge: Spracherkennung des Handys (kostenlos), sonst ElevenLabs, sonst der PC (der hat
     * noch Azure, freie KI und Whisper). Liefert die Handy-Erkennung nichts, wird trotzdem weiter versucht: viele
     * Handys geben ohne heruntergeladenes Deutsch-Paket sofort auf.
     */
    suspend fun transcribe(u: Utterance): String {
        val why = ArrayList<String>()
        val sdk33 = Build.VERSION.SDK_INT >= 33 && SpeechRecognizer.isRecognitionAvailable(context)
        // 0. Whisper (groß) über Groq: kostenlos, schnell, versteht Dialekt und mehrere Sprachen
        if (prefs.freiGroq.isNotEmpty()) {
            runCatching { withContext(Dispatchers.IO) { groqStt(u.wav()) } }
                .onSuccess { if (it.isNotBlank()) { lastProblem = ""; return it } else why += "Whisper: nichts erkannt" }
                .onFailure { why += "Whisper: ${it.message}" }
        }
        // 1. Auf dem Handy, offline (schnell, kostenlos) – sofern das deutsche Paket da ist
        if (sdk33 && SpeechRecognizer.isOnDeviceRecognitionAvailable(context) && System.currentTimeMillis() > offlineMissingUntil) {
            androidStt(u, true, why)?.takeIf { it.isNotBlank() }?.let { lastProblem = ""; return it }
            if (lastSttError == 13 || lastSttError == 12) { // Sprache nicht verfügbar: Paket fehlt
                offlineMissingUntil = System.currentTimeMillis() + 10 * 60_000
                askOfflineDownload()
            }
        }
        // 2. Azure (5 Stunden im Monat kostenlos), Schlüssel kommt vom PC
        if (prefs.azureKey.isNotEmpty()) {
            runCatching { withContext(Dispatchers.IO) { azureStt(u.wav()) } }
                .onSuccess { if (it.isNotBlank()) { lastProblem = ""; return it } else why += "Azure: nichts erkannt" }
                .onFailure { why += "Azure: ${it.message}" }
        }
        // 3. ElevenLabs (auch wenn Nova mit der kostenlosen Stimme spricht)
        if (prefs.elevenKey.isNotEmpty()) {
            runCatching { withContext(Dispatchers.IO) { elevenStt(u.wav()) } }
                .onSuccess { if (it.isNotBlank()) { lastProblem = ""; return it } else why += "ElevenLabs: nichts erkannt" }
                .onFailure { why += "ElevenLabs: ${it.message}" }
        }
        // 4. Der PC (hat noch freie KI und Whisper)
        viaPc?.let { pc ->
            val r = withContext(Dispatchers.IO) { pc(u.wav()) }
            if (r.first.isNotBlank()) { lastProblem = ""; return r.first }
            why += "PC: ${r.second.ifBlank { "nichts erkannt" }}"
        }
        // 5. Google online (klappt nicht auf jedem Handy mit eigener Aufnahme)
        if (sdk33) androidStt(u, false, why)?.takeIf { it.isNotBlank() }?.let { lastProblem = ""; return it }
        if (!sdk33) why += "Handy-Erkennung braucht Android 13"
        lastProblem = why.joinToString("; ")
        return ""
    }

    /** Die eigene Aufnahme an die Android-Spracherkennung geben (ab Android 13). null = ging nicht. */
    private suspend fun androidStt(u: Utterance, onDevice: Boolean, why: MutableList<String>): String? =
        runCatching { androidSttRaw(u, onDevice) }.getOrElse { null }.also { r ->
            if (r == null) why += (if (onDevice) "Handy-Erkennung (offline)" else "Google-Erkennung") + " Fehler $lastSttError"
            else if (r.isBlank()) why += (if (onDevice) "Handy-Erkennung (offline)" else "Google-Erkennung") + ": nichts erkannt"
        }

    @Volatile private var lastSttError = 0

    private suspend fun androidSttRaw(u: Utterance, onDevice: Boolean): String? {
        if (Build.VERSION.SDK_INT < 33) return null
        val pipe = ParcelFileDescriptor.createPipe()
        // Aufnahme in die Leitung schreiben (+ etwas Stille, damit die Erkennung das Ende sicher merkt)
        Thread {
            runCatching {
                FileOutputStream(pipe[1].fileDescriptor).use { out ->
                    val bb = ByteBuffer.allocate(u.pcm.size * 2 + Ear.RATE).order(ByteOrder.LITTLE_ENDIAN)
                    u.pcm.forEach { bb.putShort(it) }
                    out.write(bb.array())
                }
            }
            runCatching { pipe[1].close() }
        }.start()
        val result = CompletableDeferred<String?>()
        val recognizer = withContext(Dispatchers.Main) {
            val r = if (onDevice) SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
            else SpeechRecognizer.createSpeechRecognizer(context)
            r.setRecognitionListener(object : RecognitionListener {
                override fun onResults(results: Bundle?) {
                    result.complete(results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull() ?: "")
                }
                override fun onError(error: Int) {
                    lastSttError = error
                    result.complete(if (error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) "" else null)
                }
                override fun onReadyForSpeech(params: Bundle?) {}
                override fun onBeginningOfSpeech() {}
                override fun onRmsChanged(rmsdB: Float) {}
                override fun onBufferReceived(buffer: ByteArray?) {}
                override fun onEndOfSpeech() {}
                override fun onPartialResults(partialResults: Bundle?) {}
                override fun onEvent(eventType: Int, params: Bundle?) {}
            })
            val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE, "de-DE")
                .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, onDevice)
                .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, pipe[0])
                .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
                .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, AudioFormat.ENCODING_PCM_16BIT)
                .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, Ear.RATE)
            r.startListening(intent)
            r
        }
        val text = withTimeoutOrNull(10_000) { result.await() }
        withContext(Dispatchers.Main) { runCatching { recognizer.destroy() } }
        runCatching { pipe[0].close() }
        return text?.trim()
    }

    /** Das deutsche Offline-Sprachpaket herunterladen lassen (Android fragt bzw. lädt im Hintergrund). */
    private fun askOfflineDownload() {
        if (downloadAsked || Build.VERSION.SDK_INT < 33) return
        downloadAsked = true
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            runCatching {
                val r = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
                r.triggerModelDownload(Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).putExtra(RecognizerIntent.EXTRA_LANGUAGE, "de-DE"))
                android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({ runCatching { r.destroy() } }, 5000)
            }
        }
    }

    private fun azureStt(wav: ByteArray): String {
        val region = prefs.azureRegion.ifBlank { "westeurope" }
        val (status, bytes) = Http.request(
            "https://$region.stt.speech.microsoft.com/speech/recognition/conversation/cognitiveservices/v1?language=de-DE",
            "POST",
            mapOf("Ocp-Apim-Subscription-Key" to prefs.azureKey),
            wav,
            contentType = "audio/wav; codecs=audio/pcm; samplerate=16000",
            timeoutMs = 15_000,
        )
        val text = String(bytes)
        if (status != 200) throw HttpException(status, if (status == 401) "Schlüssel ungültig" else "Fehler $status")
        return JSONObject(text).optString("DisplayText").trim()
    }

    private fun groqStt(wav: ByteArray): String {
        val boundary = "nova" + UUID.randomUUID().toString().replace("-", "")
        val out = ByteArrayOutputStream()
        fun field(name: String, value: String) {
            out.write("--$boundary\r\nContent-Disposition: form-data; name=\"$name\"\r\n\r\n$value\r\n".toByteArray())
        }
        field("model", "whisper-large-v3")
        field("temperature", "0")
        field("prompt", "Gespräch mit Nova, dem Assistenten von ${prefs.userName}. Er spricht Südtiroler Dialekt (Deutsch), " +
            "manchmal Italienisch oder Englisch. Schreib es in normalem Deutsch bzw. der gesprochenen Sprache.")
        out.write(("--$boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"aufnahme.wav\"\r\n" +
            "Content-Type: audio/wav\r\n\r\n").toByteArray())
        out.write(wav)
        out.write("\r\n--$boundary--\r\n".toByteArray())
        val (status, bytes) = Http.request(
            "https://api.groq.com/openai/v1/audio/transcriptions", "POST",
            mapOf("Authorization" to "Bearer ${prefs.freiGroq}"), out.toByteArray(),
            contentType = "multipart/form-data; boundary=$boundary", timeoutMs = 15_000,
        )
        val text = String(bytes)
        if (status != 200) throw HttpException(status, if (status == 429) "Groq-Limit erreicht" else "Groq-Fehler $status")
        val t = JSONObject(text).optString("text").trim()
        // Whisper erfindet bei Stille gern Untertitel-Sätze: die zählen nicht
        val l = t.lowercase()
        return if (listOf("untertitel", "fürs zuschauen", "copyright", "amara.org", "zdf", "südtiroler dialekt").any { it in l }) "" else t
    }

    private fun elevenStt(wav: ByteArray): String {
        val boundary = "nova" + UUID.randomUUID().toString().replace("-", "")
        val out = ByteArrayOutputStream()
        fun field(name: String, value: String) {
            out.write("--$boundary\r\nContent-Disposition: form-data; name=\"$name\"\r\n\r\n$value\r\n".toByteArray())
        }
        field("model_id", prefs.sttModel)
        field("language_code", prefs.language)
        out.write(
            ("--$boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"aufnahme.wav\"\r\n" +
                "Content-Type: audio/wav\r\n\r\n").toByteArray()
        )
        out.write(wav)
        out.write("\r\n--$boundary--\r\n".toByteArray())
        val (status, bytes) = Http.request(
            "https://api.elevenlabs.io/v1/speech-to-text",
            "POST",
            mapOf("xi-api-key" to prefs.elevenKey),
            out.toByteArray(),
            contentType = "multipart/form-data; boundary=$boundary",
        )
        val text = String(bytes)
        if (status != 200) throw HttpException(status, explain(status, text))
        return JSONObject(text).optString("text").trim()
    }

    private fun explain(status: Int, body: String) = if (body.contains("quota", true) || body.contains("credits", true)) "ElevenLabs-Credits aufgebraucht." else when (status) {
        401 -> "ElevenLabs-Schlüssel ungültig."
        402 -> "ElevenLabs verlangt ein Abo für diese Stimme."
        429 -> "ElevenLabs-Kontingent erschöpft."
        else -> "ElevenLabs-Fehler $status: ${body.take(150)}"
    }

    companion object {
        val GEMINI_TTS = listOf(
            "gemini-3.8-flash-tts", "gemini-3.8-flash-lite-tts", "gemini-3.1-flash-tts-preview",
            "gemini-2.5-flash-tts", "gemini-2.5-flash-preview-tts", "gemini-2.5-pro-preview-tts",
        )
        /** Pro Modell: bis wann (Millisekunden) es im Gratis-Limit ist */
        val modelPause = java.util.concurrent.ConcurrentHashMap<String, Long>()

        /** Minutenlimit laut retryDelay (sonst 60 s); Tageslimit bis zum Reset um 09:00 UTC. */
        fun retrySecs(body: String, nowMs: Long = System.currentTimeMillis()): Long {
            if (body.contains("PerDay")) {
                val day = 86_400_000L
                var reset = nowMs - nowMs % day + 9 * 3_600_000L
                if (reset <= nowMs) reset += day
                return (reset - nowMs) / 1000
            }
            val d = Regex("\"retryDelay\"\\s*:\\s*\"([0-9.]+)s\"").find(body)?.groupValues?.get(1)?.toDoubleOrNull()
            return if (d != null) kotlin.math.ceil(d).toLong() + 2 else 60
        }
        @Volatile private var geminiModel: String? = null

        /** Antwort von Gemini (inlineData) -> WAV-Bytes */
        fun geminiWav(r: JSONObject): ByteArray? {
            val parts = r.optJSONArray("candidates")?.optJSONObject(0)?.optJSONObject("content")?.optJSONArray("parts") ?: return null
            for (i in 0 until parts.length()) {
                val d = parts.optJSONObject(i)?.let { it.optJSONObject("inlineData") ?: it.optJSONObject("inline_data") } ?: continue
                val raw = android.util.Base64.decode(d.optString("data"), android.util.Base64.DEFAULT)
                val mime = (d.optString("mimeType").ifEmpty { d.optString("mime_type") }).lowercase()
                if (mime.contains("wav") || (raw.size > 4 && String(raw, 0, 4) == "RIFF")) return raw
                val rate = Regex("rate=(\\d+)").find(mime)?.groupValues?.get(1)?.toIntOrNull() ?: 24_000
                return wavFromPcm(raw, rate)
            }
            return null
        }

        fun wavFromPcm(pcm: ByteArray, rate: Int): ByteArray {
            val b = java.nio.ByteBuffer.allocate(44 + pcm.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            b.put("RIFF".toByteArray()).putInt(36 + pcm.size).put("WAVEfmt ".toByteArray()).putInt(16)
                .putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
                .put("data".toByteArray()).putInt(pcm.size).put(pcm)
            return b.array()
        }
    }
}
