package dev.mangareader.app

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StartGateTest {
    private val pool = Executors.newCachedThreadPool { r -> Thread(r).apply { isDaemon = true } }
    private fun ms(from: Long) = (System.nanoTime() - from) / 1_000_000

    @Test(timeout = 8000)
    fun a_start_that_does_not_answer_is_an_error_the_caller_sees() {
        val gate = StartGate<String>(200, pool)
        val hang = CountDownLatch(1)
        val t0 = System.nanoTime()
        val r = gate.get { hang.await(); Result.success("late") }
        assertTrue(r.isFailure)
        assertEquals(StartGate.TOO_SLOW, r.exceptionOrNull()?.message)
        assertTrue("answered after ${ms(t0)} ms", ms(t0) < 2000)
        hang.countDown()
    }

    @Test(timeout = 8000)
    fun later_calls_do_not_queue_behind_a_start_that_hangs() {
        val gate = StartGate<String>(200, pool)
        val hang = CountDownLatch(1)
        gate.get { hang.await(); Result.success("late") }
        val t0 = System.nanoTime()
        val second = gate.get { throw AssertionError("a second start must not begin while the first still runs") }
        assertTrue(second.isFailure)
        assertTrue("took ${ms(t0)} ms", ms(t0) < 100)
        hang.countDown()
    }

    @Test(timeout = 8000)
    fun nothing_is_locked_while_a_start_runs() {
        val gate = StartGate<String>(5000, pool)
        val hang = CountDownLatch(1)
        val started = CountDownLatch(1)
        pool.execute { gate.get { started.countDown(); hang.await(); Result.success("x") } }
        assertTrue(started.await(3, TimeUnit.SECONDS))
        val answered = CountDownLatch(1)
        pool.execute { gate.current(); answered.countDown() }
        assertTrue("looking at the add-on waited for its start", answered.await(1, TimeUnit.SECONDS))
        hang.countDown()
    }

    @Test(timeout = 8000)
    fun a_start_that_finishes_late_is_there_for_the_next_call() {
        val gate = StartGate<String>(100, pool)
        val hang = CountDownLatch(1)
        assertTrue(gate.get { hang.await(); Result.success("late") }.isFailure)
        hang.countDown()
        val give = System.nanoTime()
        while (gate.current() == null && ms(give) < 3000) Thread.sleep(10)
        assertEquals("late", gate.get { throw AssertionError("it is started already") }.getOrNull())
    }

    @Test
    fun a_start_is_kept_and_not_repeated_and_a_failure_is_tried_again() {
        val gate = StartGate<String>(1000, pool)
        val n = AtomicInteger()
        assertTrue(gate.get { n.incrementAndGet(); Result.failure(IllegalStateException("no room")) }.isFailure)
        assertEquals("no room", gate.get { n.incrementAndGet(); Result.failure(IllegalStateException("no room")) }.exceptionOrNull()?.message)
        assertEquals(2, n.get())
        assertEquals("up", gate.get { Result.success("up") }.getOrNull())
        assertEquals("up", gate.get { n.incrementAndGet(); Result.success("again") }.getOrNull())
        assertEquals(2, n.get())
        assertEquals("up", gate.clear())
        assertNull(gate.current())
    }

    @Test(timeout = 8000)
    fun a_stop_is_handed_to_a_worker_and_given_up_on_after_its_limit() {
        val hang = CountDownLatch(1)
        val t0 = System.nanoTime()
        assertFalse(Limits.runWithin(150) { hang.await() })
        assertTrue(ms(t0) < 2000)
        assertTrue(Limits.runWithin(1000) { })
        hang.countDown()
    }

    @Test(timeout = 8000)
    fun the_players_close_never_waits_behind_a_call_that_hangs() {
        val calls = TorrentioCalls()
        val hang = CountDownLatch(1)
        calls.run { hang.await() }
        val closed = CountDownLatch(1)
        calls.close { closed.countDown() }
        assertTrue("the close waited behind the hung call", closed.await(1, TimeUnit.SECONDS))
        hang.countDown()
    }
}
