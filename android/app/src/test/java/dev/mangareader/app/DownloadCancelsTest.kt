package dev.mangareader.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DownloadCancelsTest {
    @Test
    fun cancelStopsTheJobHoldingTheOldTicket() {
        val c = DownloadCancels()
        val t = c.ticket(7)
        assertFalse(c.isCancelled(7, t))
        c.cancel(7)
        assertTrue(c.isCancelled(7, t))
    }

    @Test
    fun aNewDownloadAfterCancelIsNotCancelled() {
        val c = DownloadCancels()
        val old = c.ticket(7)
        c.cancel(7)
        val fresh = c.ticket(7)
        assertTrue(c.isCancelled(7, old))
        assertFalse(c.isCancelled(7, fresh))
    }

    @Test
    fun otherDownloadsAreUntouched() {
        val c = DownloadCancels()
        val t = c.ticket(8)
        c.cancel(7)
        assertFalse(c.isCancelled(8, t))
    }
}
