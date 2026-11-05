package de.varo.nova

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.max
import kotlin.math.sqrt

/** Mikrofon mit einfacher Spracherkennung: nimmt einen gesprochenen Satz auf (Anfang bis Pause). */
class Ear(private val onLevel: (Float) -> Unit) {
    companion object {
        const val RATE = 16_000
        private const val FRAME = 320 // 20 ms
    }

    private val lock = Mutex()

    /**
     * Wartet bis zu [waitForSpeechMs] auf Sprache und nimmt sie bis zur Pause auf. Gibt WAV-Daten zurück oder null
     * (nichts gesagt / abgebrochen). [cancel] wird laufend gefragt.
     */
    @SuppressLint("MissingPermission")
    suspend fun record(waitForSpeechMs: Long, cancel: () -> Boolean): ByteArray? = lock.withLock {
        withContext(Dispatchers.IO) {
            val min = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val rec = AudioRecord(
                MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT, max(min, FRAME * 2 * 10),
            )
            if (rec.state != AudioRecord.STATE_INITIALIZED) {
                rec.release()
                throw IllegalStateException("Mikrofon nicht verfügbar")
            }
            try {
                rec.startRecording()
                capture(rec, waitForSpeechMs, cancel)
            } finally {
                runCatching { rec.stop() }
                rec.release()
                onLevel(0f)
            }
        }
    }

    private fun capture(rec: AudioRecord, waitForSpeechMs: Long, cancel: () -> Boolean): ByteArray? {
        val frame = ShortArray(FRAME)
        val preRoll = ArrayDeque<ShortArray>()
        val speech = ArrayList<ShortArray>()
        var noise = 300.0
        var started = false
        var voicedFrames = 0
        var loud = 0
        var silentFrames = 0
        val start = System.currentTimeMillis()
        var frames = 0
        while (!cancel()) {
            val n = rec.read(frame, 0, FRAME)
            if (n <= 0) continue
            frames++
            var sum = 0.0
            for (i in 0 until n) sum += frame[i].toDouble() * frame[i]
            val rms = sqrt(sum / n)
            val threshold = max(450.0, noise * 2.8)
            onLevel((rms / 4000.0).coerceIn(0.0, 1.0).toFloat())
            val copy = frame.copyOf(n)
            if (!started) {
                // Hintergrundgeräusch langsam mitlernen (die ersten 300 ms schneller)
                noise = if (frames < 15) (noise * 0.7 + rms * 0.3) else (noise * 0.98 + rms * 0.02)
                preRoll.addLast(copy)
                if (preRoll.size > 15) preRoll.removeFirst()
                loud = if (rms > threshold) loud + 1 else 0
                if (loud >= 3) {
                    started = true
                    speech.addAll(preRoll)
                    voicedFrames = loud
                    silentFrames = 0
                } else if (System.currentTimeMillis() - start > waitForSpeechMs) {
                    return null
                }
            } else {
                speech.add(copy)
                if (rms > threshold) {
                    voicedFrames++
                    silentFrames = 0
                } else {
                    silentFrames++
                }
                // 0,8 s Pause = Satzende; höchstens 15 s am Stück
                if (silentFrames >= 40 || speech.size >= 750) break
            }
        }
        if (!started || voicedFrames < 12) return null
        return wav(speech)
    }

    private fun wav(frames: List<ShortArray>): ByteArray {
        val samples = frames.sumOf { it.size }
        val pcm = ByteBuffer.allocate(samples * 2).order(ByteOrder.LITTLE_ENDIAN)
        frames.forEach { f -> f.forEach { pcm.putShort(it) } }
        val data = pcm.array()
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
