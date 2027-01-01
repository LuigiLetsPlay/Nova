package de.varo.nova

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File

class BrilleTest {
    private fun m(app: String, chat: String, wer: String, text: String, zeit: Long, gruppe: Boolean = false) =
        Messages.Incoming(app, "pkg.$app", if (gruppe) "$wer in $chat" else chat, text, zeit, null, "key-$app-$chat", chat, wer, gruppe)

    private val alle = listOf(
        m("WhatsApp", "Luigi", "Luigi", "Bist du da?", 1000), m("WhatsApp", "Luigi", "Luigi", "Kommst du um 8?", 5000),
        m("WhatsApp", "Fußball", "Max", "Training fällt aus", 3000, true), m("WhatsApp", "Fußball", "Tom", "Ok", 3500, true),
        m("Discord", "Luigi", "Luigi", "gg", 4000),
    )

    /** Dieselben Werte rechnet brille-web/krypto.js (handySchluessel); der Text wurde dort versiegelt. */
    @Test fun rechnetWieDieBrille() {
        val k = BrilleKrypto.keys("0123456789abcdef".repeat(4))
        assertEquals("novah00a13b70d036758798e715c8", k.frageTopic)
        assertEquals("novahc3307cf191153abfa370e081", k.antwortTopic)
        assertEquals("""{"hallo":"Grüße"}""", String(RelayCrypto.open(k.key, "KKzPbH1qgx25+N3DFahFVChUp0XnaghmUr2+IW5nsK5Tg9KNCukYrPCakMBZA3Q=")!!))
    }

    @Test fun schluesselAusDemLink() {
        val k = "0123456789abcdef".repeat(4)
        assertEquals(k, BrilleKrypto.ausLink(" https://beispiel.github.io/nova-brille/#k=$k \n"))
        assertEquals(k, BrilleKrypto.ausLink(k))
        assertNull(BrilleKrypto.ausLink("https://beispiel.github.io/nova-brille/"))
        assertNull(BrilleKrypto.ausLink("https://beispiel.github.io/#k=kurz"))
        assertNull(BrilleKrypto.ausLink(""))
    }

    @Test fun chatsNeuesterZuerst() {
        val c = BrilleAnsicht.chats(alle, "")
        assertEquals(listOf("Luigi", "Luigi", "Fußball"), c.map { it[0].chat })
        assertEquals(listOf("Bist du da?", "Kommst du um 8?"), c[0].map { it.text })
        assertEquals(1, BrilleAnsicht.chats(alle, "discord").size)
        assertEquals("Fußball", BrilleAnsicht.chats(alle, "WhatsApp", "max").single()[0].chat)
        assertTrue(BrilleAnsicht.alsJson(c).getJSONObject(2).getBoolean("gruppe"))
    }

    @Test fun antwortNurAnEindeutige() {
        val ja = { _: Messages.Incoming -> true }
        assertNull(BrilleAnsicht.empfaenger(alle, "Luigi", "", ja).first) // WhatsApp und Discord
        assertEquals("WhatsApp", BrilleAnsicht.empfaenger(alle, "luigi", "whatsapp", ja).first!!.app)
        assertNull(BrilleAnsicht.empfaenger(alle, "Anna", "", ja).first)
        assertNull(BrilleAnsicht.empfaenger(alle, "", "", ja).first)
        assertNull(BrilleAnsicht.empfaenger(alle, "Luigi", "WhatsApp") { false }.first)
    }

    @Test fun meldungOhneInhalt() {
        val einer = BrilleAnsicht.meldung(alle.take(2))
        assertEquals("Luigi hat dir auf WhatsApp geschrieben.", einer.getString("text"))
        assertEquals("In der Gruppe Fußball auf WhatsApp gibt es 2 neue Nachrichten.", BrilleAnsicht.meldung(alle.subList(2, 4)).getString("text"))
        assertTrue(BrilleAnsicht.meldung(alle).getBoolean("mehrere"))
        assertTrue("Kommst" !in einer.toString())
    }

    @Test fun faktenAusDemWissen() {
        val w = "Was du über ihn weißt (ID in Klammern):\n[vorlieben]\n- (3) Trinkt gern Eistee\nProfil:\n- ort: Südtirol"
        assertEquals(listOf("Trinkt gern Eistee", "Mag Schach"), BrilleAnsicht.fakten(w, listOf("Mag Schach")))
    }

    @Test fun schnelleWerkzeuge() {
        assertEquals(Words.Media.Play("Queen"), BrilleAnsicht.musik("play", " Queen "))
        assertEquals(Words.Media.Play(null), BrilleAnsicht.musik("Play", ""))
        assertEquals(Words.Media.Volume(false), BrilleAnsicht.musik("leiser", ""))
        assertNull(BrilleAnsicht.musik("löschen", ""))
        // Nichts, was verschickt, löscht oder den PC steuert, darf Google direkt auslösen
        assertTrue(BrilleAnsicht.KURZ.none { Regex("senden|loeschen|nachricht|whatsapp|pc|bildschirm|antwort").containsMatchIn(it) })
        assertEquals("musik", BrilleAnsicht.MUSIK_DEF.getString("name"))
    }

    @Test fun musikOhneLuegen() {
        val l = Launcher.Lied("Don't Stop Me Now", "Queen", true)
        assertTrue(Launcher.passt("Don't stop me now von Queen", l))
        assertTrue(Launcher.passt("Queen", l))
        assertFalse(Launcher.passt("Blinding Lights von The Weeknd", l))
        assertEquals("Es läuft „Don't Stop Me Now“ von Queen.", Launcher.ergebnis("Queen", l, true))
        // Falsches Lied, gar nichts, oder nicht nachsehbar: nie „läuft“ behaupten
        assertTrue(Launcher.ergebnis("Blinding Lights", l, true).startsWith("Gewünscht war „Blinding Lights“, es läuft aber"))
        assertEquals("Das hat nicht geklappt, es spielt gerade nichts.", Launcher.ergebnis("Queen", l.copy(spielt = false), true))
        assertTrue("sehe ich nicht" in Launcher.ergebnis("Queen", null, false))
    }

    /** Handy-Ersatz für den Browser-Test: NOVA_BRILLE_LIVE = Sekunden, NOVA_BRILLE_DIR = Ordner, NOVA_BRILLE_ROHR = Dienst. */
    @Test fun live() {
        val sekunden = System.getenv("NOVA_BRILLE_LIVE")?.toLongOrNull()
        assumeTrue(sekunden != null)
        val dir = File(System.getenv("NOVA_BRILLE_DIR")!!)
        val notiz = { s: String -> File(dir, "handy.log").appendText(s + "\n") }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val l = BrilleLeitung(System.getenv("NOVA_BRILLE_TOKEN")!!, System.getenv("NOVA_BRILLE_ROHR")!!, scope, log = { notiz("log $it") }) { r ->
            notiz("${r.optString("art")} ${JSONObject(r.toString()).apply { remove("id"); remove("zeit"); remove("von") }}")
            when (r.optString("art")) {
                "hallo" -> JSONObject().put("typ", "da").put("geraet", "handy").put("direkt", System.getenv("NOVA_BRILLE_OHNE_KEY") == null).put("nachrichten", true)
                "direkt" -> JSONObject().put("typ", "direkt").put("key", "testkey").put("name", "Test").put("fakten", org.json.JSONArray(listOf("Trinkt gern Eistee")))
                    .put("termine", org.json.JSONArray(listOf("2027-01-02 18:00 Zahnarzt"))).put("stand", "01.01., 20:00")
                    .put("werkzeuge", org.json.JSONArray(listOf(BrilleAnsicht.MUSIK_DEF, JSONObject("""{"name":"liste_hinzufuegen","description":"Auf eine Liste","input_schema":{"type":"object","properties":{"liste":{"type":"string"},"eintrag":{"type":"string"}},"required":["eintrag"]}}"""))))
                "werkzeug" -> JSONObject().put("typ", "antwort").put("antwort", "Vorgemerkt: ${r.optJSONObject("input")}")
                "nachrichten" -> JSONObject().put("typ", "chats").put("kanaele", BrilleAnsicht.alsJson(BrilleAnsicht.chats(alle, r.optString("app"), r.optString("wer"))))
                "empfaenger" -> BrilleAnsicht.empfaenger(alle, r.optString("an"), r.optString("app")) { true }.let { (x, grund) ->
                    if (x == null) JSONObject().put("typ", "fehler").put("fehler", grund) else JSONObject().put("typ", "empfaenger").put("ziel", x.key).put("chat", x.chat).put("app", x.app)
                }
                "senden" -> JSONObject().put("typ", "antwort").put("antwort", "Gesendet")
                "frage" -> JSONObject().put("typ", "antwort").put("antwort", "Erledigt am Handy.")
                else -> null
            }
        }
        runBlocking {
            l.start()
            File(dir, "bereit").writeText("ja")
            repeat((sekunden!! * 5).toInt()) {
                if (File(dir, "stop").exists()) return@repeat
                File(dir, "melde").takeIf { it.exists() }?.let { f ->
                    val n = f.readText().trim(); f.delete()
                    notiz("gemeldet ${l.melde(BrilleAnsicht.meldung(if (n == "gruppe") alle.subList(2, 4) else alle.take(2)))} offen=${l.offen()}")
                }
                File(dir, "schub").takeIf { it.exists() }?.let { f -> f.delete(); notiz("geschoben ${l.melde(JSONObject().put("typ", "chats").put("schub", true).put("kanaele", BrilleAnsicht.alsJson(BrilleAnsicht.chats(alle, ""))))}") }
                File(dir, "offen").writeText("${l.offen()}")
                delay(200)
            }
        }
        l.stop(); scope.cancel()
    }
}
