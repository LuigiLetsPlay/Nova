package de.varo.nova

import org.junit.Assert.assertEquals
import org.junit.Test

class GoogleVoiceTest {
    @Test
    fun googleLimitWaitsAsLongAsGoogleSays() {
        val now = 1_794_784_200_000L // 23:10 UTC
        assertEquals(39L, Voice.retrySecs("""{"retryDelay": "37s"}""", now))
        assertEquals((9 * 60 + 50) * 60L, Voice.retrySecs("""{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}""", now))
        assertEquals(60L, Voice.retrySecs("{}", now))
    }
}
