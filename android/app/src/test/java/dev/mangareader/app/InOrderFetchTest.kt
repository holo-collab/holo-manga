package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.atomic.AtomicInteger

class InOrderFetchTest {
    @Test
    fun piecesAreWrittenInOrderThoughTheyFinishOutOfOrder() {
        val written = ArrayList<Int>()
        EpisodeDownloader.fetchInOrder(start = 0, count = 12, parallel = 4,
            fetch = { i -> Thread.sleep(((12 - i) % 4) * 15L); byteArrayOf(i.toByte()) },
            write = { i, data -> assertEquals(i.toByte(), data[0]); written += i })
        assertEquals((0 until 12).toList(), written)
    }

    @Test
    fun neverMoreThanParallelAtOnce() {
        val running = AtomicInteger(0)
        val most = AtomicInteger(0)
        EpisodeDownloader.fetchInOrder(start = 3, count = 20, parallel = 3,
            fetch = { _ ->
                val now = running.incrementAndGet()
                most.accumulateAndGet(now) { a, b -> maxOf(a, b) }
                Thread.sleep(10)
                running.decrementAndGet()
                ByteArray(1)
            },
            write = { _, _ -> })
        assertTrue("at most 3 at once, saw ${most.get()}", most.get() <= 3)
        assertTrue("actually ran in parallel", most.get() >= 2)
    }

    @Test
    fun aFailedPieceStopsTheDownload() {
        val written = ArrayList<Int>()
        val err = runCatching {
            EpisodeDownloader.fetchInOrder(start = 0, count = 10, parallel = 4,
                fetch = { i -> if (i == 5) throw java.io.IOException("HTTP 503") else ByteArray(1) },
                write = { i, _ -> written += i })
        }.exceptionOrNull()
        assertEquals("HTTP 503", err?.message)
        assertEquals((0 until 5).toList(), written)
    }
}
