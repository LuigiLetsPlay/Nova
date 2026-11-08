package de.varo.nova

import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.PI
import kotlin.math.abs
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
        val f0 = pitch(pcm) ?: return out
        return out + f0
    }

    /** Die ersten 24 Merkmale sind die Klangfarbe, danach (falls messbar) die Tonhöhe als ln(Hz). */
    const val TIMBRE = 2 * (CEPS - 1)
    /** Mindest-Spielraum der Tonhöhe (ln): ~25 %. Männer- und Frauenstimmen liegen meist 50–80 % auseinander. */
    const val PITCH_MIN = 0.22

    /**
     * Tonhöhe des Satzes: Median von ln(Grundton) über die stimmhaften Stellen (50–400 Hz, Autokorrelation).
     * Die Klangfarbe allein verwechselt Stimmen leicht; die Tonhöhe trennt z. B. dich sicher von deiner Freundin.
     */
    fun pitch(pcm: ShortArray): Double? {
        val pw = 640; val minLag = 40; val maxLag = 320
        val frames = ArrayList<Pair<Double, Int>>()
        val seg = DoubleArray(pw + maxLag)
        val r = DoubleArray(maxLag + 1)
        var pos = 0
        while (pos + pw + maxLag <= pcm.size) {
            var mean = 0.0
            for (i in seg.indices) { seg[i] = pcm[pos + i].toDouble(); mean += seg[i] }
            mean /= seg.size
            for (i in seg.indices) seg[i] -= mean
            var e0 = 0.0
            for (i in 0 until pw) e0 += seg[i] * seg[i]
            if (e0 > 1.0) {
                var best = 0.0; var bestLag = 0
                for (lag in minLag..maxLag) {
                    var c = 0.0; var el = 0.0
                    for (i in 0 until pw) { c += seg[i] * seg[i + lag]; el += seg[i + lag] * seg[i + lag] }
                    r[lag] = c / max(1e-9, sqrt(e0 * el))
                    if (r[lag] > best) { best = r[lag]; bestLag = lag }
                }
                if (best > 0.5) {
                    // kleinste Verzögerung mit fast gleich starkem Gipfel (sonst landet man eine Oktave zu tief)
                    val lag = (minLag..bestLag).firstOrNull { l ->
                        r[l] >= 0.9 * best && (l == maxLag || r[l] >= r[l + 1]) && r[l] >= r[l - 1]
                    } ?: bestLag
                    frames.add(e0 to lag)
                }
            }
            pos += 2 * HOP
        }
        if (frames.size < 12) return null
        val cut = frames.map { it.first }.sorted()[frames.size / 3]
        val f0 = frames.filter { it.first >= cut }.map { ln(RATE.toDouble() / it.second) }.sorted()
        return f0[f0.size / 2]
    }

    /** [pitchMean]/[pitchSd]: Tonhöhe deiner Stimme (ln Hz); NaN bei alten Abdrücken ohne Tonhöhe. */
    class Profile(val mean: DoubleArray, val scale: DoubleArray, val threshold: Double,
                  val pitchMean: Double = Double.NaN, val pitchSd: Double = Double.NaN) {
        fun distance(f: DoubleArray): Double {
            val n = minOf(f.size, mean.size, TIMBRE).coerceAtLeast(1)
            return sqrt((0 until n).sumOf { val d = (f[it] - mean[it]) / scale[it]; d * d } / n)
        }
        /** Passt die Tonhöhe (Spielraum × factor)? Ohne Messung: ja. */
        fun pitchOk(f: DoubleArray, factor: Double = 1.0): Boolean {
            if (pitchMean.isNaN() || f.size <= TIMBRE) return true
            return abs(f[TIMBRE] - pitchMean) <= max(3 * pitchSd, PITCH_MIN) * factor
        }
        fun toJson(): String = JSONObject().put("mean", JSONArray(mean.toList())).put("scale", JSONArray(scale.toList()))
            .put("threshold", threshold).also { if (!pitchMean.isNaN()) it.put("pitch", JSONArray(listOf(pitchMean, pitchSd))) }.toString()

        companion object {
            fun fromJson(s: String): Profile? = runCatching {
                val o = JSONObject(s)
                val m = o.getJSONArray("mean"); val sc = o.getJSONArray("scale")
                val p = o.optJSONArray("pitch")
                Profile(DoubleArray(m.length()) { m.getDouble(it) }, DoubleArray(sc.length()) { sc.getDouble(it) }, o.getDouble("threshold"),
                    p?.optDouble(0) ?: Double.NaN, p?.optDouble(1) ?: Double.NaN)
            }.getOrNull()
        }
    }

    /** Aus mehreren eingelernten Sätzen ein Profil bauen. */
    fun enroll(samples: List<DoubleArray>): Profile {
        require(samples.size >= 3) { "Mindestens drei Sätze" }
        require(samples.all { it.size >= TIMBRE }) { "Ungültige Probe" }
        val dim = TIMBRE
        val mean = DoubleArray(dim) { d -> samples.map { it[d] }.average() }
        // Streuung je Merkmal, mit Untergrenze (sonst wird ein zufällig ruhiges Merkmal überbewertet)
        val spread = DoubleArray(dim) { d -> sqrt(samples.sumOf { (it[d] - mean[d]).let { x -> x * x } } / samples.size) }
        val floor = spread.sorted()[dim / 2]
        val scale = DoubleArray(dim) { max(spread[it], floor) + 0.15 * (if (it < dim / 2) 1.0 else 0.5) }
        val pitches = samples.filter { it.size > TIMBRE }.map { it[TIMBRE] }
        var pm = Double.NaN; var psd = Double.NaN
        if (pitches.size >= 3) {
            pm = pitches.average()
            psd = max(0.04, sqrt(pitches.sumOf { (it - pm) * (it - pm) } / pitches.size))
        }
        val p0 = Profile(mean, scale, 0.0)
        // Schwelle über der Abweichung deiner eigenen Sätze (seit 0.21 enger: fremde Stimmen kamen zu leicht durch)
        val own = samples.maxOf { p0.distance(it) }
        return Profile(mean, scale, max(1.9, own * 1.8), pm, psd)
    }

    /** Ist das die eingelernte Stimme? (true, wenn kein Profil oder der Satz zu kurz zum Prüfen ist) */
    fun matches(profile: Profile?, pcm: ShortArray): Pair<Boolean, Double> {
        if (profile == null) return true to 0.0
        val f = features(pcm) ?: return true to 0.0
        val d = profile.distance(f)
        return (d <= profile.threshold * SOFT && profile.pitchOk(f)) to d
    }

    /** Zwischen Schwelle und Schwelle×SOFT gilt eine Stimme noch als deine (nur nicht zum Dazulernen). */
    const val SOFT = 1.2
    /** Nur so sicher erkannte Sätze lernt Nova als deine dazu (sonst schleicht sich eine fremde Stimme ein) */
    const val LEARN = 0.85
    /** Abstand, bis zu dem eine fremde Stimme als bekannte Person gilt */
    const val GUEST_MAX = 2.6
    /** Bis zu diesem Vielfachen der Schwelle darf „ich bin Varo“ eine Stimme als deine dazulernen */
    const val CLAIM_MAX = 2.0
    const val MAX_SAMPLES = 60
}

/** Wer spricht? */
sealed class Who {
    object Owner : Who()
    data class Guest(val name: String) : Who()
    object Unknown : Who()
}

/**
 * Wer spricht? Lernt dabei deine Stimme weiter (jeder sicher erkannte Satz macht den Abdruck besser) und erkennt
 * andere Menschen wieder, die sich Nova schon vorgestellt haben. [load]/[save] lesen und schreiben die Daten.
 */
class Voices(private val load: (String) -> String, private val save: (String, String) -> Unit) {
    companion object {
        const val PRINT = "voice_print"
        const val SAMPLES = "voice_samples"
        const val PEOPLE = "voice_people"
    }

    class Person(val name: String, val samples: MutableList<DoubleArray> = ArrayList(), val notes: MutableList<String> = ArrayList())

    @Volatile var lastUnknown: DoubleArray? = null

    fun profile(): VoicePrint.Profile? = VoicePrint.Profile.fromJson(load(PRINT))

    private fun arr(a: DoubleArray) = JSONArray(a.toList())
    private fun back(a: JSONArray) = DoubleArray(a.length()) { a.getDouble(it) }

    fun samples(): MutableList<DoubleArray> = runCatching {
        val a = JSONArray(load(SAMPLES))
        MutableList(a.length()) { back(a.getJSONArray(it)) }
    }.getOrDefault(ArrayList())

    private fun saveSamples(all: List<DoubleArray>) = save(SAMPLES, JSONArray().also { a -> all.forEach { a.put(arr(it)) } }.toString())

    fun people(): MutableList<Person> = runCatching {
        val a = JSONArray(load(PEOPLE))
        MutableList(a.length()) { i ->
            val o = a.getJSONObject(i)
            val sa = o.optJSONArray("samples") ?: JSONArray()
            val na = o.optJSONArray("notes") ?: JSONArray()
            Person(o.getString("name"), MutableList(sa.length()) { back(sa.getJSONArray(it)) }, MutableList(na.length()) { na.getString(it) })
        }
    }.getOrDefault(ArrayList())

    private fun savePeople(p: List<Person>) = save(PEOPLE, JSONArray().also { a ->
        p.forEach { x ->
            a.put(JSONObject().put("name", x.name).put("samples", JSONArray().also { s -> x.samples.forEach { s.put(arr(it)) } })
                .put("notes", JSONArray(x.notes)))
        }
    }.toString())

    /** Einlernen: Abdruck aus den Sätzen bauen, die Sätze als erste Proben behalten. */
    fun enroll(samples: List<DoubleArray>): VoicePrint.Profile {
        val p = VoicePrint.enroll(samples)
        save(PRINT, p.toJson())
        saveSamples(samples)
        return p
    }

    private fun addOwnerSample(f: DoubleArray, rebuildNow: Boolean) {
        val all = samples()
        all.add(f)
        while (all.size > VoicePrint.MAX_SAMPLES) all.removeAt(0)
        if ((rebuildNow || all.size % 5 == 0) && all.size >= 3) save(PRINT, VoicePrint.enroll(all).toJson())
        saveSamples(all)
    }

    /** Wer spricht? Ohne Abdruck oder bei zu kurzem Satz: du. */
    fun identify(pcm: ShortArray): Pair<Who, Double> {
        val owner = profile() ?: return Who.Owner to 0.0
        val f = VoicePrint.features(pcm) ?: return Who.Owner to 0.0
        val d = owner.distance(f)
        // andere Tonhöhe: sicher nicht du, egal wie ähnlich die Klangfarbe ist
        val pitchOk = owner.pitchOk(f)
        if (pitchOk && d <= owner.threshold * VoicePrint.LEARN && owner.pitchOk(f, 0.8)) { addOwnerSample(f, false); return Who.Owner to d }
        if (pitchOk && d <= owner.threshold * VoicePrint.SOFT) return Who.Owner to d
        val people = people()
        var best = -1; var bd = Double.MAX_VALUE
        people.forEachIndexed { i, p ->
            if (p.samples.isEmpty()) return@forEachIndexed
            val mean = DoubleArray(VoicePrint.TIMBRE) { k -> p.samples.sumOf { it.getOrElse(k) { 0.0 } } / p.samples.size }
            val ps = p.samples.filter { it.size > VoicePrint.TIMBRE }.map { it[VoicePrint.TIMBRE] }
            val g = VoicePrint.Profile(mean, owner.scale, 0.0, if (ps.isEmpty()) Double.NaN else ps.average(), 0.05)
            val gd = if (g.pitchOk(f)) g.distance(f) else Double.MAX_VALUE
            if (gd < bd) { bd = gd; best = i }
        }
        if (best >= 0 && bd <= VoicePrint.GUEST_MAX) {
            val p = people[best]
            p.samples.add(f)
            while (p.samples.size > 20) p.samples.removeAt(0)
            savePeople(people)
            return Who.Guest(p.name) to bd
        }
        lastUnknown = f
        return Who.Unknown to (if (pitchOk) d else max(d, owner.threshold * 10))
    }

    /** Die „fremde“ Stimme sagt, sie sei du: liegt sie halbwegs nah an deinem Abdruck, lernt Nova sie dazu. */
    fun claimOwner(): Boolean {
        val f = lastUnknown ?: return true
        val owner = profile() ?: return true
        if (owner.distance(f) > owner.threshold * VoicePrint.CLAIM_MAX || !owner.pitchOk(f, 1.5)) return false
        lastUnknown = null
        addOwnerSample(f, true)
        return true
    }

    /** Die zuletzt gehörte fremde Stimme bekommt einen Namen. */
    fun assign(name: String): String {
        val n = name.trim()
        if (n.isEmpty()) return "Name fehlt."
        val people = people()
        val p = people.find { it.name.equals(n, true) } ?: Person(n).also { people.add(it) }
        val f = lastUnknown
        lastUnknown = null
        if (f != null) p.samples.add(f)
        savePeople(people)
        return if (f != null) "Stimme von $n gespeichert. Beim nächsten Mal erkennst du $n." else "$n gemerkt."
    }

    fun note(name: String, text: String): String {
        val people = people()
        val p = people.find { it.name.equals(name.trim(), true) } ?: return "$name kenne ich noch nicht (erst stimme_zuordnen)."
        if (text.isNotBlank() && text.trim() !in p.notes) p.notes.add(text.trim())
        while (p.notes.size > 15) p.notes.removeAt(0)
        savePeople(people)
        return "Gemerkt."
    }

    fun about(name: String): String =
        people().find { it.name.equals(name, true) }?.notes?.takeIf { it.isNotEmpty() }?.joinToString("; ") ?: "noch nichts"
}
