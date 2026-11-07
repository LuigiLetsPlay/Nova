package de.varo.nova

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class FreeDirectTest {
    @Test
    fun translatesBothWays() {
        val system = JSONArray().put(JSONObject().put("type", "text").put("text", "Du bist Nova."))
        val messages = JSONArray()
            .put(JSONObject().put("role", "user").put("content", "Merk dir: Pizza"))
            .put(JSONObject().put("role", "assistant").put("content", JSONArray()
                .put(JSONObject().put("type", "tool_use").put("id", "t1").put("name", "fakt_merken").put("input", JSONObject().put("fakt", "Pizza")))))
            .put(JSONObject().put("role", "user").put("content", JSONArray()
                .put(JSONObject().put("type", "tool_result").put("tool_use_id", "t1").put("content", "ok"))))
        val o = FreeDirect.toOpenAi(system, messages)
        assertEquals("system", o.getJSONObject(0).getString("role"))
        assertEquals("fakt_merken", o.getJSONObject(2).getJSONArray("tool_calls").getJSONObject(0).getJSONObject("function").getString("name"))
        assertEquals("tool", o.getJSONObject(3).getString("role"))
        assertEquals("t1", o.getJSONObject(3).getString("tool_call_id"))

        val r = JSONObject().put("choices", JSONArray().put(JSONObject().put("message", JSONObject()
            .put("content", "Gemerkt.")
            .put("tool_calls", JSONArray().put(JSONObject().put("id", "c1").put("type", "function")
                .put("function", JSONObject().put("name", "liste_anzeigen").put("arguments", "{\"liste\":\"Einkauf\"}")))))))
        val c = FreeDirect.fromOpenAi(r).getJSONArray("content")
        assertEquals("Gemerkt.", c.getJSONObject(0).getString("text"))
        assertEquals("Einkauf", c.getJSONObject(1).getJSONObject("input").getString("liste"))
    }
}
