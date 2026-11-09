package de.varo.nova

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.audiofx.NoiseSuppressor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/** Ein gesprochener Satz: 16 kHz, mono, 16 Bit. */
class Utterance(val pcm: ShortArray) {
    val seconds get() = pcm.size / Ear.RATE.toFloat()
    fun wav(): ByteArray = Ear.wav(pcm)
}

/**
 * Mikrofon mit Spracherkennung „wann redet er, wann hört er auf“:
 * - Tiefe Brummgeräusche werden herausgefiltert, das Grundrauschen wird laufend mitgelernt.
 * - Sprache beginnt erst nach mehreren lauten Stücken hintereinander (kein Anspringen bei Klacken).
 * - Das Satzende wartet eine natürliche Pause ab; bei längeren Sätzen etwas länger.
 * [onSpeech] meldet, ob gerade jemand spricht (dann leuchtet die Welle), [onLevel] die Lautstärke.
 */
class Ear(private val onLevel: (Float) -> Unit, private val onSpeech: (Boolean) -> Unit = {}) {
    companion object {
        const val RATE = 16_000
        private const val FRAME = 320 // 20 ms

        fun wav(pcm: ShortArray): ByteArray {
            val data = ByteBuffer.allocate(pcm.size * 2).order(ByteOrder.LITTLE_ENDIAN).also { b -> pcm.forEach { b.putShort(it) } }.array()
            val h = ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN)
            h.put("RIFF".toByteArray()); h.putInt(36 + data.size); h.put("WAVE".toByteArray())
            h.put("fmt ".toByteArray()); h.putInt(16); h.putShort(1); h.putShort(1)
            h.putInt(RATE); h.putInt(RATE * 2); h.putShort(2); h.putShort(16)
            h.put("data".toByteArray()); h.putInt(data.size)
            val out = ByteArrayOutputStream()
            out.write(h.array()); out.write(data)
            return out.toByteArray()
        }
    }

    private val lock = Mutex()

    /** Wie viele dB über dem Grundrauschen als Sprache zählen (Empfindlichkeit 1..5). */
    var sensitivity = 3

    /** Zweimal schnippen weckt Nova. [snapped] wird true, wenn gerade ein Schnipp-Paar erkannt wurde. */
    var snapWake = true
    @Volatile var snapped = false

    /**
     * Wartet bis zu [waitForSpeechMs] auf Sprache und nimmt sie bis zur Pause auf. Gibt null zurück, wenn nichts
     * gesagt wurde oder [cancel] true wird.
     */
    @SuppressLint("MissingPermission")
    suspend fun record(waitForSpeechMs: Long, cancel: () -> Boolean): Utterance? = lock.withLock {
        withContext(Dispatchers.IO) {
            val minBuf = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val rec = AudioRecord(
                MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT, max(minBuf, FRAME * 2 * 10),
            )
            if (rec.state != AudioRecord.STATE_INITIALIZED) {
                rec.release()
                throw IllegalStateException("Mikrofon nicht verfügbar")
            }
            val ns = if (NoiseSuppressor.isAvailable()) runCatching { NoiseSuppressor.create(rec.audioSessionId)?.apply { enabled = true } }.getOrNull() else null
            try {
                rec.startRecording()
                capture(rec, waitForSpeechMs, cancel)
            } finally {
                runCatching { rec.stop() }
                ns?.release()
                rec.release()
                onLevel(0f)
                onSpeech(false)
            }
        }
    }

    private fun capture(rec: AudioRecord, waitForSpeechMs: Long, cancel: () -> Boolean): Utterance? {
        val frame = ShortArray(FRAME)
        val preRoll = ArrayDeque<ShortArray>()
        val speech = ArrayList<ShortArray>()
        val margin = when (sensitivity) { 1 -> 15.0; 2 -> 12.0; 4 -> 7.5; 5 -> 6.0; else -> 9.5 }
        var noiseDb = 35.0
        var started = false
        var voiced = 0
        var loud = 0
        var silent = 0
        var frames = 0
        var hp = 0.0
        var prevIn = 0.0
        var lastSnap = 0L
        var snapArmed = true
        var quietPeak = 300.0
        val start = System.currentTimeMillis()
        while (!cancel()) {
            val n = rec.read(frame, 0, FRAME)
            if (n <= 0) continue
            frames++
            // Hochpass (~120 Hz) gegen Brummen und Trittschall, dann Energie in dB
            var sum = 0.0
            for (i in 0 until n) {
                val x = frame[i].toDouble()
                hp = 0.955 * (hp + x - prevIn)
                prevIn = x
                sum += hp * hp
            }
            val rms = sqrt(sum / n)
            val db = 20 * log10(max(rms, 1.0))
            val copy = frame.copyOf(n)
            val isLoud = db > noiseDb + margin
            if (!started && snapWake) {
                // Fingerschnippen: kurzer, sehr lauter, breitbandiger Knall (viele Nulldurchgänge = hohe Frequenzen)
                var peak = 0; var zc = 0; var prev = 0
                for (i in 0 until n) {
                    val x = frame[i].toInt()
                    if (kotlin.math.abs(x) > peak) peak = kotlin.math.abs(x)
                    if ((x >= 0) != (prev >= 0)) zc++
                    prev = x
                }
                val snapLike = peak > max(1500.0, quietPeak * 8) && zc > 90
                val tnow = System.currentTimeMillis()
                if (snapLike && snapArmed) {
                    snapArmed = false
                    if (lastSnap > 0 && tnow - lastSnap in 110..900) { snapped = true; onLevel(0f); onSpeech(false); return null }
                    lastSnap = tnow
                } else if (!snapLike) {
                    if (peak < quietPeak * 3) snapArmed = true
                    quietPeak = quietPeak * 0.97 + peak * 0.03
                }
            }
            if (!started) {
                // Grundrauschen: sinkt schnell mit, steigt nur langsam (sonst lernt es Sprache als Rauschen)
                noiseDb = if (frames == 1) db
                else if (frames < 10) noiseDb * 0.7 + db * 0.3
                else if (db < noiseDb) noiseDb * 0.8 + db * 0.2 else noiseDb + min(0.15, (db - noiseDb) * 0.02)
                preRoll.addLast(copy)
                if (preRoll.size > 20) preRoll.removeFirst()
                loud = if (isLoud) loud + 1 else max(0, loud - 1)
                if (loud >= 4) {
                    started = true
                    onSpeech(true)
                    speech.addAll(preRoll)
                    voiced = loud
                    silent = 0
                } else if (System.currentTimeMillis() - start > waitForSpeechMs) {
                    return null
                }
            } else {
                speech.add(copy)
                if (isLoud) { voiced++; silent = 0 } else silent++
                // Satzende: 0,7 s Pause, bei längeren Sätzen bis 1 s (Denkpausen); höchstens 20 s am Stück
                val pause = if (voiced > 100) 50 else 35
                if (silent >= pause || speech.size >= 1000) break
            }
            onLevel(((db - noiseDb) / 30.0).coerceIn(0.0, 1.0).toFloat())
        }
        if (!started || voiced < 15) return null
        // Stille am Ende abschneiden
        val keep = speech.size - max(0, silent - 10)
        val pcm = ShortArray(speech.take(keep).sumOf { it.size })
        var o = 0
        for (f in speech.take(keep)) { f.copyInto(pcm, o); o += f.size }
        return Utterance(pcm)
    }
}
