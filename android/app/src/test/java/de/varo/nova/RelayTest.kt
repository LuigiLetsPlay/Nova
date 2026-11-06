package de.varo.nova

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Muss genau zu nova-core/src/relay.rs passen, sonst verstehen sich Handy und PC übers Internet nicht. */
class RelayTest {
    @Test fun sameTopicsAsPc() {
        assertEquals("nova9f265837a048598bf40cfc6f", RelayCrypto.keys("0123456789abcdef").pcTopic)
    }

    @Test fun opensWhatPcSealed() {
        val k = RelayCrypto.keys("0123456789abcdef")
        assertEquals("Nova", String(RelayCrypto.open(k.key, "AAECAwQFBgcICQoLXK5lz/XhU4X8BPsYEjlc6C2Xz1U=")!!))
    }

    @Test fun roundTripAndTamper() {
        val k = RelayCrypto.keys("abc")
        val sealed = RelayCrypto.seal(k.key, "Hallo".toByteArray())
        assertEquals("Hallo", String(RelayCrypto.open(k.key, sealed)!!))
        assertNull(RelayCrypto.open(RelayCrypto.keys("xyz").key, sealed))
        assertTrue(k.pcTopic != k.handyTopic)
    }
}

class WebLocalTest {
    @Test fun parsesDuckDuckGo() {
        val html = """<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa&amp;rut=x">Beispiel &amp; Co</a>
            <a class="result__snippet" href="x">Ein <b>Test</b></a>"""
        assertEquals(listOf(Triple("Beispiel & Co", "https://example.com/a", "Ein Test")), WebLocal.parse(html))
    }
}
