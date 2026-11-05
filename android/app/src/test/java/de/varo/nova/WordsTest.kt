package de.varo.nova

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WordsTest {
    @Test
    fun wakeWord() {
        assertEquals("wie spät ist es?", Words.splitWake("Nova, wie spät ist es?", "nova"))
        assertEquals("", Words.splitWake("Hey Nova", "nova"))
        assertNull(Words.splitWake("Ich mag Supernova", "nova"))
    }

    @Test
    fun switching() {
        assertEquals(Words.Target.HANDY, Words.switchCommand("NOVA SWITCH HANDY"))
        assertEquals(Words.Target.PC, Words.switchCommand("Nova, switch PC!"))
        assertEquals(Words.Target.PC, Words.switchCommand("Nova switch PC."))
        assertNull(Words.switchCommand("Nova switch"))
        assertNull(Words.switchCommand("Ich will nachher mein Handy auf den PC switchen und dann noch Musik hören"))
    }
}
