package de.varo.nova

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WordsTest {
    @Test
    fun wakeWord() {
        assertEquals("wie spät ist es?", Words.splitWake("Nova, wie spät ist es?", "nova"))
        assertEquals("", Words.splitWake("Hey Nova", "nova"))
        assertNull(Words.splitWake("Ich mag Supernova", "nova"))
        assertEquals("Mach das Licht aus", Words.splitWake("Mach das Licht aus, Nova.", "nova"))
        assertNull(Words.splitWake("Wir reden später über Nova", "nova"))
    }

    @Test
    fun switching() {
        assertEquals(Words.Target.HANDY, Words.switchCommand("NOVA SWITCH HANDY"))
        assertEquals(Words.Target.HANDY, Words.switchCommand("Du sollst bitte auf mein Handy springen"))
        assertEquals(Words.Target.PC, Words.switchCommand("Spring zurück auf den PC"))
        assertNull(Words.switchCommand("Mein Handy ist kaputt"))
        assertEquals(Words.Target.PC, Words.switchCommand("Nova, switch PC!"))
        assertEquals(Words.Target.PC, Words.switchCommand("Nova switch PC."))
        assertNull(Words.switchCommand("Nova switch"))
        assertEquals(Words.Target.PC, Words.switchCommand("Nova, swich zum PC"))
        assertEquals(Words.Target.PC, Words.switchCommand("Nova PC"))
        assertEquals(Words.Target.PC, Words.switchCommand("Wechsel bitte auf den Computer"))
        assertNull(Words.switchCommand("mach den PC an"))
        assertNull(Words.switchCommand("Ich will nachher mein Handy auf den PC switchen und dann noch Musik hören"))
    }

    @Test
    fun addressed() {
        assertEquals(Words.Verdict.JA, Words.addressed("Nova, wie spät ist es?", "nova", false))
        assertEquals(Words.Verdict.JA, Words.addressed("Hey Nova mach Musik an", "nova", false))
        assertEquals(Words.Verdict.UNSICHER, Words.addressed("Nova ist echt cool", "nova", false))
        assertEquals(Words.Verdict.UNSICHER, Words.addressed("Frag mal Nova danach", "nova", false))
        assertEquals(Words.Verdict.NEIN, Words.addressed("Was machst du heute?", "nova", false))
        assertEquals(Words.Verdict.UNSICHER, Words.addressed("Und morgen?", "nova", true))
        assertEquals(true, Words.fallback("Das rote bitte", true, "Welches meinst du?"))
        assertEquals(false, Words.fallback("Kannst du das lauter machen?", true))
        assertEquals(false, Words.fallback("Ja okay", true))
        assertEquals(false, Words.fallback("hm okay", true, "Soll ich?"))
    }

    @Test
    fun yesOnlyWhenHeMeansIt() {
        listOf("ja", "Ja, mach", "okay", "Jo nimm die API").forEach { assertTrue(it, Words.isYes(it)) }
        listOf("nein", "lass mal", "ja nicht", "Wie spät ist es?").forEach { assertFalse(it, Words.isYes(it)) }
    }

    @Test
    fun phoneTasksStayOnThePhone() {
        listOf("Geh mal in mein Insta", "Schau in WhatsApp nach", "Schreib Luigi eine Nachricht").forEach { assertTrue(it, Words.isPhoneTask(it)) }
        listOf("Öffne Spotify am PC", "Programmier mir ein Skript").forEach { assertFalse(it, Words.isPhoneTask(it)) }
    }

    @Test
    fun opensAppsDirectly() {
        assertEquals("instagram", Words.openApp("Geh mal in mein Insta"))
        assertEquals("whatsapp", Words.openApp("Öffne WhatsApp"))
        assertEquals("instagram", Words.openApp("öffne bitte Instagram."))
        assertNull(Words.openApp("Öffne Spotify am PC"))
        assertNull(Words.openApp("Geh in Insta und schreib Luigi"))
    }

    @Test fun sleepCommand() {
        assertTrue(Words.isSleepCommand("Nova, geh schlafen"))
        assertTrue(Words.isSleepCommand("deaktivier dich bitte"))
        assertFalse(Words.isSleepCommand("mach Spotify Pause"))
        assertFalse(Words.isSleepCommand("wann soll ich schlafen gehen"))
    }
}
