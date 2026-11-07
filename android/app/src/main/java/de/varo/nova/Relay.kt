package de.varo.nova

import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/** Verschlüsselung und Briefkasten-Namen – genauso wie am PC (`relay.rs`). */
object RelayCrypto {
    class Keys(val pcTopic: String, val handyTopic: String, val key: ByteArray)

    private fun sha(s: String) = MessageDigest.getInstance("SHA-256").digest(s.toByteArray())
    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    fun keys(token: String) = Keys(
        "nova" + hex(sha("nova-pc:$token")).take(24),
        "nova" + hex(sha("nova-handy:$token")).take(24),
        sha("nova-key:$token"),
    )

    fun seal(key: ByteArray, plain: ByteArray): String {
        val nonce = ByteArray(12).also { SecureRandom().nextBytes(it) }
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce))
        return b64enc(nonce + c.doFinal(plain))
    }

    fun open(key: ByteArray, sealed: String): ByteArray? = runCatching {
        val raw = b64dec(sealed.trim())
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, raw, 0, 12))
        c.doFinal(raw, 12, raw.size - 12)
    }.getOrNull()

    /** Schlüssel für die Kopplungs-Antwort (genauso am PC, `link.rs` pairing_key). */
    fun pairingKey(sharedX: ByteArray, code: String): ByteArray =
        MessageDigest.getInstance("SHA-256").run {
            update("nova-koppeln:".toByteArray()); update(sharedX); update(code.toByteArray()); digest()
        }

    /** Prüfzahl beim Koppeln ohne Code (genauso am PC, `link.rs` pruefzahl): vier Ziffern aus beiden Schlüsseln. */
    fun pruefzahl(appPubDer: ByteArray, pcPoint: ByteArray): String {
        val h = MessageDigest.getInstance("SHA-256").run { update("nova-pruefzahl:".toByteArray()); update(appPubDer); update(pcPoint); digest() }
        val n = ((h[0].toLong() and 0xff) shl 24) or ((h[1].toLong() and 0xff) shl 16) or ((h[2].toLong() and 0xff) shl 8) or (h[3].toLong() and 0xff)
        return "%04d".format(n % 10_000)
    }

    fun sha256(b: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(b)

    /** Eigenes Schlüsselpaar für den Schlüsseltausch beim Koppeln (P-256). */
    fun newKeyPair(): java.security.KeyPair = java.security.KeyPairGenerator.getInstance("EC").run {
        initialize(java.security.spec.ECGenParameterSpec("secp256r1")); generateKeyPair()
    }

    /** Gemeinsames Geheimnis aus dem eigenen Schlüssel und dem öffentlichen Punkt des PCs (65 Bytes, 04|x|y). */
    fun sharedSecret(own: java.security.KeyPair, pcPoint: ByteArray): ByteArray {
        require(pcPoint.size == 65 && pcPoint[0] == 4.toByte()) { "ungültiger Schlüssel vom PC" }
        val params = (own.public as java.security.interfaces.ECPublicKey).params
        val point = java.security.spec.ECPoint(java.math.BigInteger(1, pcPoint.copyOfRange(1, 33)), java.math.BigInteger(1, pcPoint.copyOfRange(33, 65)))
        val pc = java.security.KeyFactory.getInstance("EC").generatePublic(java.security.spec.ECPublicKeySpec(point, params))
        return javax.crypto.KeyAgreement.getInstance("ECDH").run { init(own.private); doPhase(pc, true); generateSecret() }
    }

    fun b64(b: ByteArray): String = b64enc(b)
    fun unb64(s: String): ByteArray = b64dec(s)

    // java.util.Base64 (ab Android 8) läuft auch in den JVM-Tests
    private fun b64enc(b: ByteArray): String = java.util.Base64.getEncoder().encodeToString(b)
    private fun b64dec(s: String): ByteArray = java.util.Base64.getDecoder().decode(s)
}

/**
 * Fernverbindung zum PC über ntfy.sh: hört auf den Handy-Briefkasten (Antworten und Ereignisse vom PC)
 * und wirft Anfragen in den PC-Briefkasten. Funktioniert überall, wo Internet ist.
 */
class RelayClient(private val prefs: Prefs, private val onEvent: (JSONObject) -> Unit) {
    @Volatile var connected = false
        private set
    @Volatile private var running = false
    private var thread: Thread? = null
    private val pending = ConcurrentHashMap<String, CompletableFuture<JSONObject>>()

    private val base get() = prefs.relayUrl.trimEnd('/')

    fun start() {
        if (running) return
        running = true
        thread = Thread({ loop() }, "nova-relay").apply { isDaemon = true; start() }
    }

    fun stop() {
        running = false
        connected = false
        thread?.interrupt()
    }

    private fun loop() {
        var since = (System.currentTimeMillis() / 1000).toString()
        while (running) {
            if (prefs.pcToken.isEmpty() || base.isEmpty()) { Thread.sleep(10_000); continue }
            val k = RelayCrypto.keys(prefs.pcToken)
            try {
                val c = URL("$base/${k.handyTopic}/json?since=$since").openConnection() as HttpURLConnection
                c.connectTimeout = 15_000
                c.readTimeout = 120_000 // ntfy schickt etwa jede Minute ein Lebenszeichen
                c.inputStream.use { stream ->
                    connected = true
                    val r = BufferedReader(InputStreamReader(stream))
                    while (running) {
                        val line = r.readLine() ?: break
                        val msg = runCatching { JSONObject(line) }.getOrNull() ?: continue
                        if (msg.optString("event") != "message") continue
                        since = msg.optString("id", since)
                        val text = messageText(msg) ?: continue
                        val plain = RelayCrypto.open(k.key, text) ?: continue
                        val obj = runCatching { JSONObject(String(plain)) }.getOrNull() ?: continue
                        when (obj.optString("typ")) {
                            "antwort" -> pending.remove(obj.optString("id"))?.complete(obj)
                            "ereignis" -> runCatching { onEvent(obj) }
                        }
                    }
                }
                c.disconnect()
            } catch (_: InterruptedException) {
                break
            } catch (_: Exception) {
            }
            connected = false
            if (running) runCatching { Thread.sleep(5_000) }
        }
    }

    private fun messageText(msg: JSONObject): String? {
        val att = msg.optJSONObject("attachment")?.optString("url")
        if (!att.isNullOrEmpty()) {
            if (!att.startsWith(base)) return null
            return runCatching { String(Http.request(att, timeoutMs = 20_000).second) }.getOrNull()
        }
        return msg.optString("message").takeIf { it.isNotEmpty() }
    }

    /** Anfrage an den PC übers Internet. Wirft eine Ausnahme, wenn keine Antwort kommt. */
    fun request(method: String, path: String, body: JSONObject?, timeoutMs: Long, wantAnswer: Boolean = true): JSONObject {
        if (prefs.pcToken.isEmpty()) throw IllegalStateException("nicht gekoppelt")
        val k = RelayCrypto.keys(prefs.pcToken)
        val id = UUID.randomUUID().toString()
        val req = JSONObject().put("id", id).put("zeit", System.currentTimeMillis() / 1000)
            .put("method", method).put("path", path).put("body", body ?: JSONObject.NULL)
        if (!wantAnswer) req.put("antwort", false)
        val future = CompletableFuture<JSONObject>()
        if (wantAnswer) pending[id] = future
        try {
            val (status, _) = Http.request("$base/${k.pcTopic}", "POST", body = RelayCrypto.seal(k.key, req.toString().toByteArray()).toByteArray(),
                contentType = "text/plain", timeoutMs = 15_000)
            if (status !in 200..299) throw HttpException(status, "Briefkasten antwortet mit $status")
            if (!wantAnswer) return JSONObject()
            val answer = future.get(timeoutMs, TimeUnit.MILLISECONDS)
            val st = answer.optInt("status", 200)
            val b = answer.optJSONObject("body") ?: JSONObject()
            if (st !in 200..299) throw HttpException(st, b.optString("fehler", "Fehler $st"))
            return b
        } finally {
            pending.remove(id)
        }
    }
}
