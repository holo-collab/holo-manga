package dev.mangareader.app

import android.util.Log
import okhttp3.Dns
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * Minimal Play Store debug hook stub (debuggable builds only; zero Torrentio hooks).
 */
object DebugHooks {
    private const val TAG = "HoloDebug"

    fun run(cmd: String, host: MainActivity) {
        if (!TorrentioAddon.debuggable(host)) return
        val parts = cmd.split(':')
        when (parts.firstOrNull()) {
            "stress" -> stress(parts.getOrNull(1)?.toIntOrNull() ?: 50, parts.getOrNull(2) ?: "example.com", viaApp = false)
            "stressapp" -> stress(parts.getOrNull(1)?.toIntOrNull() ?: 50, parts.getOrNull(2) ?: "example.com", viaApp = true)
            "notify" -> host.debugSampleNotification()
            "errors" -> host.debugSampleErrors()
            "play" -> host.debugPlayUrl(cmd.removePrefix("play:"))
            else -> Log.w(TAG, "unknown command $cmd")
        }
    }

    private fun stress(n: Int, name: String, viaApp: Boolean) {
        Thread {
            val dns: Dns = if (viaApp) SecureDns.dns else Dns.SYSTEM
            val pool = Executors.newFixedThreadPool(n.coerceIn(1, 400))
            val ok = AtomicInteger()
            val done = CountDownLatch(n)
            val gate = CountDownLatch(1)
            repeat(n) {
                pool.execute {
                    gate.await()
                    runCatching { dns.lookup(name); ok.incrementAndGet() }
                    done.countDown()
                }
            }
            gate.countDown()
            done.await(120, TimeUnit.SECONDS)
            pool.shutdownNow()
            Log.i(TAG, "stress viaApp=$viaApp n=$n host=$name ok=${ok.get()}")
        }.start()
    }
}
