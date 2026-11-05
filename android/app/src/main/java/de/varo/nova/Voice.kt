package de.varo.nova

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.URLEncoder
import java.util.Locale
import java.util.UUID

/** Novas Stimme (ElevenLabs, sonst die Android-Stimme) und Spracherkennung (ElevenLabs). */
class Voice(private val context: Context, private val prefs: Prefs) {
    private val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var player: MediaPlayer? = null
    private var playing: CompletableDeferred<Unit>? = null
    private var tts: TextToSpeech? = null
    private var ttsReady = false

    init {
        tts = TextToSpeech(context) { status ->
            if (status == TextToSpeech.SUCCESS) {
                tts?.language = Locale.GERMAN
                ttsReady = true
            }
        }
    }

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
        ).build()

    /** Spricht den Text und kehrt zurück, wenn er fertig ist (oder `stop()` gerufen wurde). */
    suspend fun speak(text: String) {
        if (text.isBlank()) return
        val mp3 = if (prefs.elevenKey.isNotEmpty()) {
            withContext(Dispatchers.IO) { runCatching { elevenTts(text) }.getOrNull() }
        } else null
        audio.requestAudioFocus(focus)
        try {
            if (mp3 != null) playMp3(mp3) else androidTts(text)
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

    private fun elevenTts(text: String): File {
        val voice = URLEncoder.encode(prefs.voiceId, "UTF-8")
        val body = JSONObject().put("text", text).put("model_id", prefs.ttsModel)
        val (status, bytes) = Http.request(
            "https://api.elevenlabs.io/v1/text-to-speech/$voice?output_format=mp3_44100_128",
            "POST",
            mapOf("xi-api-key" to prefs.elevenKey, "Accept" to "audio/mpeg"),
            body.toString().toByteArray(),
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
            done.await()
        } finally {
            file.delete()
        }
    }

    private suspend fun androidTts(text: String) {
        val engine = tts ?: return
        if (!ttsReady) return
        val done = CompletableDeferred<Unit>()
        playing = done
        val id = UUID.randomUUID().toString()
        engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            override fun onStart(utteranceId: String?) {}
            override fun onDone(utteranceId: String?) { done.complete(Unit) }
            @Deprecated("alt") override fun onError(utteranceId: String?) { done.complete(Unit) }
        })
        engine.speak(text, TextToSpeech.QUEUE_FLUSH, null, id)
        done.await()
    }

    /** WAV (16 kHz, mono) -> Text. */
    fun transcribe(wav: ByteArray): String {
        if (prefs.elevenKey.isEmpty()) throw IllegalStateException("Kein ElevenLabs-Schlüssel für die Spracherkennung")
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

    private fun explain(status: Int, body: String) = when (status) {
        401 -> "ElevenLabs-Schlüssel ungültig."
        402 -> "ElevenLabs verlangt ein Abo für diese Stimme."
        429 -> "ElevenLabs-Kontingent erschöpft."
        else -> "ElevenLabs-Fehler $status: ${body.take(150)}"
    }
}
