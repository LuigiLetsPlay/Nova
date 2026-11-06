package de.varo.nova

import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.ln
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Einfache Stimm-Erkennung direkt auf dem Handy (nichts geht ins Internet): Aus jedem Satz wird ein
 * „Stimmabdruck“ berechnet (Klangfarbe über MFCC-Merkmale). Beim Einlernen sprichst du ein paar Sätze, danach
 * vergleicht Nova jeden Satz mit deinem Abdruck. Das hält andere Leute zuverlässig ab, ist aber kein
 * Sicherheitsschloss wie ein Passwort (eine Aufnahme deiner Stimme könnte es täuschen).
 */
object VoicePrint {
    private const val RATE = Ear.RATE
    private const val WIN = 400 // 25 ms
    private const val HOP = 160 // 10 ms
    private const val NFFT = 512
    private const val MELS = 26
    private const val CEPS = 13

    private val window = DoubleArray(WIN) { 0.54 - 0.46 * cos(2 * PI * it / (WIN - 1)) }
    private val filters: Array<DoubleArray> by lazy { melFilters() }

    private fun hzToMel(f: Double) = 2595 * log10(1 + f / 700)
    private fun melToHz(m: Double) = 700 * (Math.pow(10.0, m / 2595) - 1)

    private fun melFilters(): Array<DoubleArray> {
        val lo = hzToMel(100.0); val hi = hzToMel(4000.0)
        val pts = DoubleArray(MELS + 2) { melToHz(lo + (hi - lo) * it / (MELS + 1)) }
        val bins = pts.map { (it / RATE * NFFT).toInt() }
        return Array(MELS) { m ->
            DoubleArray(NFFT / 2 + 1) { k ->
                val (a, b, c) = Triple(bins[m], bins[m + 1], bins[m + 2])
                when {
                    k in a until b -> (k - a).toDouble() / max(1, b - a)
                    k in b..c -> (c - k).toDouble() / max(1, c - b)
                    else -> 0.0
                }
            }
        }
    }

    private fun fft(re: DoubleArray, im: DoubleArray) {
        val n = re.size
        var j = 0
        for (i in 1 until n) {
            var bit = n shr 1
            while (j and bit != 0) { j = j xor bit; bit = bit shr 1 }
            j = j xor bit
            if (i < j) { re[i] = re[j].also { re[j] = re[i] }; im[i] = im[j].also { im[j] = im[i] } }
        }
        var len = 2
        while (len <= n) {
            val ang = -2 * PI / len
            for (i in 0 until n step len) for (k in 0 until len / 2) {
                val wr = cos(ang * k); val wi = sin(ang * k)
                val ur = re[i + k]; val ui = im[i + k]
                val vr = re[i + k + len / 2] * wr - im[i + k + len / 2] * wi
                val vi = re[i + k + len / 2] * wi + im[i + k + len / 2] * wr
                re[i + k] = ur + vr; im[i + k] = ui + vi
                re[i + k + len / 2] = ur - vr; im[i + k + len / 2] = ui - vi
            }
            len = len shl 1
        }
    }

    /** Merkmale eines Satzes (Mittelwert und Streuung von 12 MFCCs aus den lauten Stellen). null = zu kurz. */
    fun features(pcm: ShortArray): DoubleArray? {
        val frames = ArrayList<Pair<Double, DoubleArray>>()
        var pos = 0
        while (pos + WIN <= pcm.size) {
            val re = DoubleArray(NFFT); val im = DoubleArray(NFFT)
            var energy = 0.0
            for (i in 0 until WIN) {
                val x = (pcm[pos + i] - 0.97 * (if (pos + i > 0) pcm[pos + i - 1].toDouble() else 0.0)) * window[i]
                re[i] = x; energy += x * x
            }
            fft(re, im)
            val power = DoubleArray(NFFT / 2 + 1) { (re[it] * re[it] + im[it] * im[it]) / NFFT }
            val logMel = DoubleArray(MELS) { m -> ln(max(1e-6, filters[m].indices.sumOf { k -> filters[m][k] * power[k] })) }
            val c = DoubleArray(CEPS) { q -> (0 until MELS).sumOf { m -> logMel[m] * cos(PI * q * (m + 0.5) / MELS) } }
            frames.add(energy to c)
            pos += HOP
        }
        if (frames.size < 40) return null
        // nur die lauteren 60 % (Sprache, nicht die Pausen)
        val cut = frames.map { it.first }.sorted()[frames.size * 2 / 5]
        val voiced = frames.filter { it.first >= cut }.map { it.second }
        if (voiced.size < 25) return null
        val out = DoubleArray(2 * (CEPS - 1))
        for (q in 1 until CEPS) {
            val vals = voiced.map { it[q] }
            val mean = vals.average()
            out[q - 1] = mean
            out[CEPS - 1 + q - 1] = sqrt(vals.sumOf { (it - mean) * (it - mean) } / vals.size)
        }
        return out
    }

    class Profile(val mean: DoubleArray, val scale: DoubleArray, val threshold: Double) {
        fun distance(f: DoubleArray) = sqrt(f.indices.sumOf { val d = (f[it] - mean[it]) / scale[it]; d * d } / f.size)
        fun toJson(): String = JSONObject().put("mean", JSONArray(mean.toList())).put("scale", JSONArray(scale.toList()))
            .put("threshold", threshold).toString()

        companion object {
            fun fromJson(s: String): Profile? = runCatching {
                val o = JSONObject(s)
                val m = o.getJSONArray("mean"); val sc = o.getJSONArray("scale")
                Profile(DoubleArray(m.length()) { m.getDouble(it) }, DoubleArray(sc.length()) { sc.getDouble(it) }, o.getDouble("threshold"))
            }.getOrNull()
        }
    }

    /** Aus mehreren eingelernten Sätzen ein Profil bauen. */
    fun enroll(samples: List<DoubleArray>): Profile {
        require(samples.size >= 3) { "Mindestens drei Sätze" }
        val dim = samples[0].size
        val mean = DoubleArray(dim) { d -> samples.map { it[d] }.average() }
        // Streuung je Merkmal, mit Untergrenze (sonst wird ein zufällig ruhiges Merkmal überbewertet)
        val spread = DoubleArray(dim) { d -> sqrt(samples.sumOf { (it[d] - mean[d]).let { x -> x * x } } / samples.size) }
        val floor = spread.sorted()[dim / 2]
        val scale = DoubleArray(dim) { max(spread[it], floor) + 0.15 * (if (it < dim / 2) 1.0 else 0.5) }
        val p0 = Profile(mean, scale, 0.0)
        // Schwelle: großzügig über der Abweichung deiner eigenen Sätze
        val own = samples.maxOf { p0.distance(it) }
        return Profile(mean, scale, max(1.6, own * 1.8))
    }

    /** Ist das die eingelernte Stimme? (true, wenn kein Profil oder der Satz zu kurz zum Prüfen ist) */
    fun matches(profile: Profile?, pcm: ShortArray): Pair<Boolean, Double> {
        if (profile == null) return true to 0.0
        val f = features(pcm) ?: return true to 0.0
        val d = profile.distance(f)
        return (d <= profile.threshold) to d
    }
}
