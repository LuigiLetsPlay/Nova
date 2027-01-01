package de.varo.nova

import org.json.JSONArray
import org.json.JSONObject

/**
 * Freie KIs direkt vom Handy (Google AI Studio, Groq, OpenRouter), wenn der PC aus ist. Seine eigenen kostenlosen
 * Schlüssel kommen beim Koppeln vom PC. Alle drei sprechen das OpenAI-Format; Nova denkt intern im Claude-Format,
 * deshalb wird hier hin und her übersetzt. Blockierend – nur aus Dispatchers.IO aufrufen.
 */
object FreeDirect {
    class Provider(val name: String, val url: String, val key: String, val models: List<String>)

    fun providers(prefs: Prefs): List<Provider> = listOfNotNull(
        prefs.freiGroq.takeIf { it.isNotBlank() }?.let {
            Provider("Groq", "https://api.groq.com/openai/v1/chat/completions", it,
                listOf("llama-3.3-70b-versatile", "openai/gpt-oss-120b"))
        },
        prefs.freiGoogle.takeIf { it.isNotBlank() }?.let {
            Provider("Google", "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions", it,
                listOf("gemini-flash-latest", "gemini-2.5-flash"))
        },
        prefs.freiOpenrouter.takeIf { it.isNotBlank() }?.let {
            Provider("OpenRouter", "https://openrouter.ai/api/v1/chat/completions", it,
                listOf("openrouter/free", "meta-llama/llama-3.3-70b-instruct:free"))
        },
    )

    fun available(prefs: Prefs) = providers(prefs).isNotEmpty()

    /** Eine Runde: Claude-Format rein, Claude-Format ({"content": [...]}) raus. Probiert der Reihe nach alle Anbieter. */
    fun send(prefs: Prefs, system: JSONArray, messages: JSONArray, tools: JSONArray): JSONObject {
        val req = JSONObject()
            .put("messages", toOpenAi(system, messages))
            .put("max_tokens", 2000)
        if (tools.length() > 0) req.put("tools", toolsToOpenAi(tools))
        var last: Exception = IllegalStateException("Keine freien KI-Schlüssel")
        val schluss = System.currentTimeMillis() + 35_000
        for (p in providers(prefs)) for (m in p.models) {
            if (System.currentTimeMillis() > schluss) throw last
            try {
                val r = Http.json(p.url, "POST", mapOf("Authorization" to "Bearer ${p.key}"), JSONObject(req.toString()).put("model", m), timeoutMs = 15_000, connectMs = 4_000)
                return fromOpenAi(r)
            } catch (e: HttpException) {
                last = e
                // Schlüssel falsch: nächster Anbieter; sonst (Limit, Modell weg, Fehler) nächstes Modell
                if (e.status == 401 || e.status == 403) break
            } catch (e: Exception) {
                last = e
                break
            }
        }
        throw last
    }

    private fun text(blocks: JSONArray, type: String = "text"): String =
        (0 until blocks.length()).mapNotNull { blocks.optJSONObject(it) }
            .filter { it.optString("type") == type }
            .joinToString("\n") { it.optString("text") }

    fun toOpenAi(system: JSONArray, messages: JSONArray): JSONArray {
        val out = JSONArray()
        val sys = text(system)
        if (sys.isNotBlank()) out.put(JSONObject().put("role", "system").put("content", sys))
        for (i in 0 until messages.length()) {
            val m = messages.getJSONObject(i)
            val role = m.optString("role")
            val content = m.opt("content")
            if (content is String) {
                out.put(JSONObject().put("role", role).put("content", content))
                continue
            }
            val blocks = content as? JSONArray ?: continue
            if (role == "assistant") {
                val msg = JSONObject().put("role", "assistant").put("content", text(blocks))
                val calls = JSONArray()
                for (j in 0 until blocks.length()) {
                    val b = blocks.optJSONObject(j) ?: continue
                    if (b.optString("type") != "tool_use") continue
                    calls.put(JSONObject().put("id", b.optString("id")).put("type", "function").put("function",
                        JSONObject().put("name", b.optString("name")).put("arguments", (b.optJSONObject("input") ?: JSONObject()).toString())))
                }
                if (calls.length() > 0) msg.put("tool_calls", calls)
                out.put(msg)
            } else {
                for (j in 0 until blocks.length()) {
                    val b = blocks.optJSONObject(j) ?: continue
                    if (b.optString("type") != "tool_result") continue
                    val c = b.opt("content")
                    val t = if (c is JSONArray) text(c).ifBlank { "(Bild – nur mit Claude lesbar)" } else c?.toString().orEmpty()
                    out.put(JSONObject().put("role", "tool").put("tool_call_id", b.optString("tool_use_id")).put("content", t))
                }
                val t = text(blocks)
                if (t.isNotBlank()) out.put(JSONObject().put("role", "user").put("content", t))
            }
        }
        return out
    }

    fun toolsToOpenAi(tools: JSONArray): JSONArray {
        val out = JSONArray()
        for (i in 0 until tools.length()) {
            val t = tools.optJSONObject(i) ?: continue
            out.put(JSONObject().put("type", "function").put("function", JSONObject()
                .put("name", t.optString("name"))
                .put("description", t.optString("description"))
                .put("parameters", t.optJSONObject("input_schema") ?: JSONObject().put("type", "object"))))
        }
        return out
    }

    fun fromOpenAi(r: JSONObject): JSONObject {
        val msg = r.optJSONArray("choices")?.optJSONObject(0)?.optJSONObject("message") ?: JSONObject()
        val content = JSONArray()
        val t = msg.optString("content").takeIf { it.isNotBlank() && it != "null" }
        if (t != null) content.put(JSONObject().put("type", "text").put("text", t))
        val calls = msg.optJSONArray("tool_calls") ?: JSONArray()
        for (i in 0 until calls.length()) {
            val c = calls.optJSONObject(i) ?: continue
            val f = c.optJSONObject("function") ?: continue
            val input = runCatching { JSONObject(f.optString("arguments").ifBlank { "{}" }) }.getOrDefault(JSONObject())
            content.put(JSONObject().put("type", "tool_use")
                .put("id", c.optString("id").ifBlank { "frei_$i" })
                .put("name", f.optString("name"))
                .put("input", input))
        }
        return JSONObject().put("content", content)
    }
}
