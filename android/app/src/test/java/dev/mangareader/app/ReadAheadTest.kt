package dev.mangareader.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

class ReadAheadTest {
    private fun tempDir(): File = Files.createTempDirectory("readahead").toFile()

    private fun piece(i: Int) = byteArrayOf(i.toByte(), (i shr 8).toByte(), 7)

    private fun waitFor(what: String, ms: Long = 5_000, ok: () -> Boolean) {
        val end = System.currentTimeMillis() + ms
        while (!ok()) {
            if (System.currentTimeMillis() > end) fail("gave up after $ms ms waiting for: $what")
            Thread.sleep(5)
        }
    }

    @Test
    fun theFirstRequestReadsAheadToTheEndOnce() {
        val dir = tempDir()
        val calls = ConcurrentHashMap<Int, AtomicInteger>()
        val ra = ReadAhead(dir, count = 30, fetch = { i -> calls.getOrPut(i) { AtomicInteger() }.incrementAndGet(); piece(i) })
        try {
            assertArrayEquals(piece(4), ra.get(4))
            waitFor("pieces 4..29 on disk") { (4 until 30).all { File(dir, "$it.ts").exists() } }
            assertEquals((4 until 30).toSet(), calls.keys.toSet())
            assertTrue("each piece fetched once", calls.values.all { it.get() == 1 })
            assertArrayEquals(piece(17), ra.get(17))
            assertEquals(1, calls[17]!!.get())
        } finally { ra.close() }
    }

    @Test
    fun neverMoreThanTwoFetchesAtOnce() {
        val running = AtomicInteger(0)
        val most = AtomicInteger(0)
        val ra = ReadAhead(tempDir(), count = 25, fetch = { i ->
            most.accumulateAndGet(running.incrementAndGet()) { a, b -> maxOf(a, b) }
            Thread.sleep(8)
            running.decrementAndGet()
            piece(i)
        })
        try {
            ra.get(0)
            ra.get(24)
            ra.get(10)
            assertEquals(2, most.get())
        } finally { ra.close() }
    }

    @Test
    fun aJumpAheadIsServedWithoutWaitingForTheGapToFill() {
        val ra = ReadAhead(tempDir(), count = 200, fetch = { i -> Thread.sleep(20); piece(i) })
        try {
            ra.get(0)
            val t0 = System.currentTimeMillis()
            assertArrayEquals(piece(150), ra.get(150))
            // The gap 2..149 would take ~1.5 s at two at once; the jump must not wait for it.
            assertTrue("jump took ${System.currentTimeMillis() - t0} ms", System.currentTimeMillis() - t0 < 400)
        } finally { ra.close() }
    }

    @Test
    fun aPieceThatKeepsFailingIsReportedAndTheRestStillArrive() {
        val dir = tempDir()
        val ra = ReadAhead(dir, count = 8, backoffMs = 1, fetch = { i -> if (i == 3) throw IOException("HTTP 429"); piece(i) })
        try {
            ra.get(0)
            try {
                ra.get(3)
                fail("piece 3 should fail")
            } catch (e: IOException) {
                assertEquals("HTTP 429", e.message)
            }
            waitFor("pieces after the bad one") { (4 until 8).all { File(dir, "$it.ts").exists() } }
        } finally { ra.close() }
    }

    @Test
    fun afterARefusalOnlyOneFetchRunsAtATime() {
        val running = AtomicInteger(0)
        val most = AtomicInteger(0)
        val refused = AtomicInteger(0)
        val ra = ReadAhead(tempDir(), count = 40, backoffMs = 1, fetch = { i ->
            val now = running.incrementAndGet()
            try {
                if (i == 1 && refused.getAndIncrement() == 0) throw IOException("HTTP 429")
                if (refused.get() > 0 && i > 3) most.accumulateAndGet(now) { a, b -> maxOf(a, b) }
                Thread.sleep(5)
                piece(i)
            } finally { running.decrementAndGet() }
        })
        try {
            ra.get(0)
            ra.get(39)
            assertEquals(1, most.get())
        } finally { ra.close() }
    }

    @Test
    fun piecesLeftOnDiskAreReusedNextTime() {
        val dir = tempDir()
        ReadAhead(dir, count = 6, fetch = { i -> piece(i) }).apply {
            get(0)
            waitFor("all six on disk") { (0 until 6).all { File(dir, "$it.ts").exists() } }
            close()
        }
        val again = ReadAhead(dir, count = 6, fetch = { _ -> throw IOException("should not fetch") })
        try {
            assertArrayEquals(piece(5), again.get(5))
        } finally { again.close() }
    }

    @Test
    fun closingStopsReadingAhead() {
        val calls = AtomicInteger(0)
        val ra = ReadAhead(tempDir(), count = 500, fetch = { i -> calls.incrementAndGet(); Thread.sleep(5); piece(i) })
        ra.get(0)
        ra.close()
        Thread.sleep(30)
        val after = calls.get()
        Thread.sleep(60)
        assertEquals(after, calls.get())
        assertTrue(after < 500)
    }

    @Test
    fun reportsWhenEverythingAheadIsStored() {
        val reports = java.util.Collections.synchronizedList(ArrayList<Int>())
        val ra = ReadAhead(tempDir(), count = 10, fetch = { i -> piece(i) }, onCaughtUp = { n -> reports += n })
        try {
            ra.get(6)
            waitFor("caught up") { reports.isNotEmpty() }
            Thread.sleep(30)
            assertEquals(listOf(4), reports.toList())
        } finally { ra.close() }
    }

    @Test
    fun playlistListsEachPieceWithItsKey() {
        val text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:5\n#EXTINF:10,\na.ts\n" +
            "#EXT-X-KEY:METHOD=AES-128,URI=\"k.key\"\n#EXTINF:10,\nb.ts\n#EXT-X-ENDLIST\n"
        val seen = ArrayList<Pair<String, StreamProxy.Key?>>()
        StreamProxy.rewritePlaylist(text, "https://host/v/index.m3u8", onPiece = { u, k -> seen += u to k }) { u, _ -> u }
        assertEquals(listOf(
            "https://host/v/a.ts" to null,
            "https://host/v/b.ts" to StreamProxy.Key("https://host/v/k.key", "6"),
        ), seen)
    }
}
