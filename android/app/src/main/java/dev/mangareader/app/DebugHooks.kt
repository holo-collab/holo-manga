package dev.mangareader.app

import android.util.Log
import okhttp3.Dns
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * Test aids, inert unless an adb command asks for them with the `holo_debug` extra
 * (`adb shell am start -n dev.mangareader.app/.MainActivity --es holo_debug stress:150:example.com`).
 * Nothing in normal use sends it. Results go to the log, tag HoloDebug.
 */
object DebugHooks {
    private const val TAG = "HoloDebug"

    /** `stress:N:host` (N lookups at once, the phone's own lookup, no cache), `stressapp:N:host` (the same through the app's lookup), `notify`, `errors`. */
    fun run(cmd: String, host: MainActivity) {
        val parts = cmd.split(':')
        when (parts.firstOrNull()) {
            "stress" -> stress(parts.getOrNull(1)?.toIntOrNull() ?: 50, parts.getOrNull(2) ?: "example.com", viaApp = false)
            "stressapp" -> stress(parts.getOrNull(1)?.toIntOrNull() ?: 50, parts.getOrNull(2) ?: "example.com", viaApp = true)
            "notify" -> host.debugSampleNotification()
            "errors" -> host.debugSampleErrors()
            else -> Log.w(TAG, "unknown command $cmd")
        }
    }

    private fun stress(n: Int, name: String, viaApp: Boolean) {
        Thread {
            val dns: Dns = if (viaApp) SecureDns.dns else Dns.SYSTEM
            val pool = Executors.newFixedThreadPool(n.coerceIn(1, 400))
            val ok = AtomicInteger()
            val bad = java.util.concurrent.ConcurrentHashMap<String, AtomicInteger>()
            val done = CountDownLatch(n)
            val start = System.currentTimeMillis()
            val gate = CountDownLatch(1)
            repeat(n) {
                pool.execute {
                    gate.await()
                    try {
                        dns.lookup(name)
                        ok.incrementAndGet()
                    } catch (t: Throwable) {
                        bad.computeIfAbsent(t.message ?: t.javaClass.simpleName) { AtomicInteger() }.incrementAndGet()
                    }
                    done.countDown()
                }
            }
            gate.countDown()
            done.await(120, TimeUnit.SECONDS)
            pool.shutdownNow()
            Log.i(TAG, "stress viaApp=$viaApp n=$n host=$name ok=${ok.get()} failed=${n - ok.get()} in ${System.currentTimeMillis() - start} ms messages=$bad secureUsed=${SecureDns.secureAnswers.size}")
        }.start()
    }
}
