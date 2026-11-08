package de.varo.nova

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.sin
import kotlin.random.Random

/** Grobe Plausibilität: eine "Stimme" (Grundton + Obertöne) wird wiedererkannt, eine deutlich andere nicht. */
class VoicePrintTest {
    private fun voice(f0: Double, formant: Double, seed: Int): ShortArray {
        val r = Random(seed)
        val n = Ear.RATE * 2
        return ShortArray(n) { i ->
            val t = i.toDouble() / Ear.RATE
            val f = f0 * (1 + 0.03 * sin(2 * PI * 3 * t + seed))
            var x = 0.0
            for (h in 1..20) {
                val hz = f * h
                val gain = 1.0 / (1 + ((hz - formant) / 300).let { it * it })
                x += gain * sin(2 * PI * hz * t)
            }
            val env = 0.6 + 0.4 * sin(2 * PI * 2 * t + seed)
            (x * env * 3000 + r.nextGaussian() * 200).toInt().coerceIn(-32768, 32767).toShort()
        }
    }

    private fun Random.nextGaussian(): Double = (1..6).sumOf { nextDouble() } - 3.0

    @Test fun recognisesOwnVoiceOnly() {
        val own = (1..5).map { VoicePrint.features(voice(110.0 + it, 700.0 + it * 10, it))!! }
        val p = VoicePrint.enroll(own)
        assertTrue(p.distance(VoicePrint.features(voice(112.0, 720.0, 42))!!) <= p.threshold)
        assertFalse(p.distance(VoicePrint.features(voice(220.0, 1400.0, 7))!!) <= p.threshold)
    }

    @Test fun guestsAndClaim() {
        val store = HashMap<String, String>()
        val v = Voices({ store[it] ?: "" }, { k, x -> store[k] = x })
        assertTrue(v.identify(voice(112.0, 720.0, 1)).first == Who.Owner) // noch kein Abdruck
        v.enroll((1..5).map { VoicePrint.features(voice(110.0 + it, 700.0 + it * 10, it))!! })
        assertTrue(v.identify(voice(112.0, 720.0, 42)).first == Who.Owner)
        assertTrue(v.identify(voice(220.0, 1400.0, 7)).first == Who.Unknown)
        v.assign("Lisa")
        assertTrue(v.identify(voice(221.0, 1400.0, 8)).first == Who.Guest("Lisa"))
        v.note("lisa", "spielt Volleyball")
        assertTrue(v.about("Lisa").contains("Volleyball"))
        // ganz andere Stimme behauptet, er zu sein: wird nicht übernommen
        v.identify(voice(400.0, 2600.0, 9))
        assertFalse(v.claimOwner())
    }

    @Test fun pitchTellsHimFromHisGirlfriend() {
        val f0 = Math.exp(VoicePrint.pitch(voice(120.0, 700.0, 1))!!)
        assertTrue("Tonhöhe $f0", abs(f0 - 120) < 10)
        val store = HashMap<String, String>()
        val v = Voices({ store[it] ?: "" }, { k, x -> store[k] = x })
        val p = v.enroll((1..5).map { VoicePrint.features(voice(117.0 + it * 2, 700.0 + it * 10, it))!! })
        assertFalse(p.pitchMean.isNaN())
        assertTrue(v.identify(voice(121.0, 710.0, 42)).first == Who.Owner)
        // gleiche Klangfarbe, höhere Stimme: nicht er
        assertTrue(v.identify(voice(200.0, 710.0, 43)).first == Who.Unknown)
        assertFalse(v.claimOwner())
        // alter Abdruck ohne Tonhöhe geht weiter
        val old = VoicePrint.Profile.fromJson("""{"mean":[0.0],"scale":[1.0],"threshold":2.0}""")!!
        assertTrue(old.pitchOk(DoubleArray(25)))
    }
}
