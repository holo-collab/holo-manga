package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.net.UnknownHostException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class UpdateGuardTest {
    private val dnsErr = UnknownHostException("Unable to resolve host \"a.example\": No address associated with hostname")

    @Test fun twoHundredTitlesOnOneSite_neverMoreThanOneAtATime() {
        val g = UpdateGuard(spacingMs = 0)
        val inFlight = AtomicInteger(); val peak = AtomicInteger(); val total = AtomicInteger()
        val pool = Executors.newFixedThreadPool(32)
        val done = CountDownLatch(200)
        repeat(200) {
            pool.execute {
                g.run(1L) {
                    val n = inFlight.incrementAndGet()
                    peak.accumulateAndGet(n) { a, b -> maxOf(a, b) }
                    Thread.sleep(1)
                    inFlight.decrementAndGet(); total.incrementAndGet()
                }
                done.countDown()
            }
        }
        assertTrue(done.await(30, TimeUnit.SECONDS)); pool.shutdownNow()
        assertEquals(1, peak.get()); assertEquals(200, total.get())
    }

    @Test fun manySites_overallCapHolds() {
        val g = UpdateGuard(spacingMs = 0, overall = 4)
        val inFlight = AtomicInteger(); val peak = AtomicInteger()
        val pool = Executors.newFixedThreadPool(32)
        val done = CountDownLatch(60)
        repeat(60) { i ->
            pool.execute {
                g.run((i % 20).toLong()) {
                    val n = inFlight.incrementAndGet()
                    peak.accumulateAndGet(n) { a, b -> maxOf(a, b) }
                    Thread.sleep(3); inFlight.decrementAndGet()
                }
                done.countDown()
            }
        }
        assertTrue(done.await(30, TimeUnit.SECONDS)); pool.shutdownNow()
        assertTrue("peak ${peak.get()}", peak.get() <= 4 && peak.get() >= 2)
    }

    @Test fun lookupFailureIsRetriedBeforeItCounts() {
        val sleeps = ArrayList<Long>()
        val g = UpdateGuard(spacingMs = 0, sleep = { sleeps.add(it) })
        var n = 0
        val r = g.run(1L) { if (n++ < 2) throw dnsErr else "ok" }
        assertEquals("ok", r); assertEquals(listOf(1500L, 4000L), sleeps)
    }

    @Test fun afterTheRetriesTheOriginalErrorComesBack() {
        val g = UpdateGuard(spacingMs = 0, sleep = {})
        var calls = 0
        try { g.run(1L) { calls++; throw dnsErr }; fail() } catch (e: UnknownHostException) { assertTrue(e.message!!.contains("a.example")) }
        assertEquals(3, calls)
    }

    @Test fun aSiteThatKeepsFailingIsSkippedQuickly() {
        var t = 0L
        val g = UpdateGuard(spacingMs = 0, sleep = {}, now = { t })
        var calls = 0
        repeat(3) { try { g.run(1L) { calls++; throw dnsErr } } catch (_: Exception) {} }
        assertEquals(9, calls)
        try { g.run(1L) { calls++; "x" }; fail() } catch (e: SiteSkippedException) { assertTrue(e.message!!.contains("a.example")) }
        assertEquals(9, calls)
        // another site is untouched, and a manual refresh ignores the pause
        assertEquals("y", g.run(2L) { "y" })
        assertEquals("z", g.run(1L, useBreaker = false) { "z" })
        t += 61_000
        assertEquals("w", g.run(1L) { "w" })
    }

    @Test fun anAnswerFromTheSiteIsNotRetried() {
        val g = UpdateGuard(spacingMs = 0, sleep = {})
        var calls = 0
        try { g.run(1L) { calls++; throw RuntimeException("HTTP 403") }; fail() } catch (_: RuntimeException) {}
        assertEquals(1, calls)
    }

    @Test fun noNetworkAtAll_oneClearResult_noRequest() {
        val g = UpdateGuard(spacingMs = 0, online = { false })
        var calls = 0
        try { g.run(1L) { calls++; "x" }; fail() } catch (_: NoConnectionException) {}
        assertEquals(0, calls)
    }

    @Test fun stopDropsWhatWasQueued() {
        val g = UpdateGuard(spacingMs = 0)
        val old = g.ticket()
        g.stop()
        val fresh = g.ticket()
        try { g.run(1L, old) { "x" }; fail() } catch (_: UpdateStoppedException) {}
        assertEquals("ok", g.run(1L, fresh) { "ok" })
    }
}
