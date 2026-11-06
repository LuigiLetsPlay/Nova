package de.varo.nova

import org.json.JSONObject
import java.net.URLDecoder
import java.net.URLEncoder

/** Internet direkt vom Handy, wenn der PC nicht erreichbar ist: Seiten über Jina Reader, Suche über DuckDuckGo. */
object WebLocal {
    private const val UA = "Mozilla/5.0 (Linux; Android) Nova"

    fun run(name: String, input: JSONObject): String = runCatching {
        when (name) {
            "webseite_lesen" -> read(input.optString("url"))
            "internet_suchen" -> search(input.optString("anfrage"))
            else -> "Dafür muss der PC an sein."
        }
    }.getOrElse { "Das Internet ist gerade nicht erreichbar (${it.message})." }

    fun read(url: String): String {
        if (!url.startsWith("http")) return "Bitte eine vollständige Adresse mit https://"
        val (status, bytes) = Http.request("https://r.jina.ai/$url", headers = mapOf("Accept" to "text/plain", "User-Agent" to UA), timeoutMs = 40_000)
        if (status != 200) return "Seite ließ sich nicht lesen (Fehler $status)."
        return String(bytes).trim().take(12_000)
    }

    fun search(q: String): String {
        val (_, bytes) = Http.request(
            "https://html.duckduckgo.com/html/?kl=de-de&q=" + URLEncoder.encode(q, "UTF-8"),
            headers = mapOf("User-Agent" to UA), timeoutMs = 30_000,
        )
        val hits = parse(String(bytes))
        return if (hits.isEmpty()) "Keine Treffer." else hits.take(8).joinToString("\n") { (t, u, sn) -> "- $t\n  $u\n  $sn" }
    }

    private fun strip(s: String) = s.replace(Regex("<[^>]*>"), "").replace("&amp;", "&").replace("&quot;", "\"")
        .replace("&#x27;", "'").replace(Regex("\\s+"), " ").trim()

    fun parse(html: String): List<Triple<String, String, String>> =
        html.split("class=\"result__a\"").drop(1).mapNotNull { part ->
            val href = part.substringAfter("href=\"", "").substringBefore('"').replace("&amp;", "&")
            val url = if (href.contains("uddg=")) URLDecoder.decode(href.substringAfter("uddg=").substringBefore('&'), "UTF-8") else href
            val title = strip(part.substringAfter('>', "").substringBefore("</a"))
            val snippet = strip(part.substringAfter("class=\"result__snippet\"", "").substringAfter('>', "").substringBefore("</a"))
            if (url.isEmpty() || url.contains("duckduckgo.com/y.js")) null else Triple(title, url, snippet)
        }
}
