package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AiringAlertTest {
    @Test fun parsesRustSnakeCaseAndCamelCaseJson() {
        val raw = """
            [
              {"manga_id":10,"anilist_id":154587,"title":"Frieren","episode":7,"airing_at":1700003600,"lead_mins":30},
              {"mangaId":11,"anilistId":21,"title":"One Piece","episode":1100,"airingAt":1700007200,"leadMins":15},
              {"title":"","episode":1,"airing_at":1700003600,"lead_mins":30},
              {"title":"Disabled","episode":1,"airing_at":1700003600,"lead_mins":0}
            ]
        """.trimIndent()
        val parsed = AiringAlertScheduler.parseAlerts(raw)
        assertEquals(2, parsed.size)
        assertEquals("Frieren", parsed[0].title)
        assertEquals(7, parsed[0].episode)
        assertEquals(30, parsed[0].leadMins)
        assertEquals("One Piece", parsed[1].title)
        assertEquals(15, parsed[1].leadMins)
    }

    @Test fun windowHelpersHandleFutureActiveAndExpiredAlerts() {
        val a = AiringAlertScheduler.Alert(
            mangaId = 1L,
            anilistId = 154587L,
            title = "Frieren",
            episode = 7,
            airingAtSec = 10_000L,
            leadMins = 30,
        )
        val trigger = 10_000_000L - 30 * 60_000L
        assertTrue(AiringAlertScheduler.shouldSchedule(a, trigger - 1_000L))
        assertFalse(AiringAlertScheduler.shouldShowNow(a, trigger - 1_000L))
        assertFalse(AiringAlertScheduler.shouldSchedule(a, trigger + 1_000L))
        assertTrue(AiringAlertScheduler.shouldShowNow(a, trigger + 1_000L))
        assertTrue(AiringAlertScheduler.shouldShowNow(a, 10_000_000L + 10 * 60_000L))
        assertFalse(AiringAlertScheduler.shouldShowNow(a, 10_000_000L + 20 * 60_000L))
        assertNotEquals(
            AiringAlertScheduler.notifIdFor(154587L, 7),
            AiringAlertScheduler.notifIdFor(154587L, 8),
        )
    }
}
