package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Asking a site for an episode's video list: one longer wait, one automatic retry, then the message. */
class PatienceTest {
    @Test
    fun two_waits_of_fifteen_seconds_make_thirty() {
        assertEquals(listOf(15L, 15L), Patience.waitsS(10L))
        assertEquals(30L, Patience.waitsS(10L).sum())
    }

    @Test
    fun a_longer_own_wait_is_kept_without_a_retry() {
        // The add-on's own waits (a minute and a half for sharers) are already long: no second round.
        assertEquals(listOf(90L), Patience.waitsS(90L))
        assertTrue(Patience.waitsS(30L).size == 1)
    }
}
