package de.varo.nova

import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL

class HttpException(val status: Int, message: String) : Exception(message)

/** Kleiner HTTP-Helfer (ohne Bibliotheken). Blockiert – nur aus Dispatchers.IO aufrufen. */
object Http {
    fun request(
        url: String,
        method: String = "GET",
        headers: Map<String, String> = emptyMap(),
        body: ByteArray? = null,
        contentType: String = "application/json",
        timeoutMs: Int = 60_000,
        connectMs: Int = 8_000,
    ): Pair<Int, ByteArray> {
        val c = URL(url).openConnection() as HttpURLConnection
        c.requestMethod = method
        c.connectTimeout = minOf(timeoutMs, connectMs)
        c.readTimeout = timeoutMs
        headers.forEach { (k, v) -> c.setRequestProperty(k, v) }
        try {
            if (body != null) {
                c.doOutput = true
                c.setRequestProperty("Content-Type", contentType)
                c.setFixedLengthStreamingMode(body.size)
                c.outputStream.use { it.write(body) }
            }
            val status = c.responseCode
            val stream = if (status in 200..299) c.inputStream else c.errorStream
            val out = ByteArrayOutputStream()
            stream?.use { it.copyTo(out) }
            return status to out.toByteArray()
        } finally {
            c.disconnect()
        }
    }

    fun json(
        url: String,
        method: String = "GET",
        headers: Map<String, String> = emptyMap(),
        body: JSONObject? = null,
        timeoutMs: Int = 60_000,
        connectMs: Int = 8_000,
    ): JSONObject {
        val (status, bytes) = request(url, method, headers, body?.toString()?.toByteArray(), timeoutMs = timeoutMs, connectMs = connectMs)
        val text = String(bytes)
        val obj = runCatching { JSONObject(text) }.getOrNull()
        if (status !in 200..299) {
            val msg = obj?.optJSONObject("error")?.optString("message")?.takeIf { it.isNotEmpty() }
                ?: obj?.optString("fehler")?.takeIf { it.isNotEmpty() }
                ?: text.take(200)
            throw HttpException(status, msg)
        }
        return obj ?: JSONObject()
    }
}
