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

    /** Whether a hook may run here: the add-on's walk and liveupdate/airing probes are for debuggable builds only. */
    fun allowed(cmd: String, debuggable: Boolean): Boolean =
        debuggable || (cmd.substringBefore(':') != "tiovideos" && cmd.substringBefore(':') != "liveupdate" && cmd.substringBefore(':') != "airingtest")

    /** `stress:N:host` (N lookups at once, the phone's own lookup, no cache), `stressapp:N:host` (the same through the app's lookup), `notify`, `errors`. */
    fun run(cmd: String, host: MainActivity) {
        if (!allowed(cmd, TorrentioAddon.debuggable(host))) {
            Log.w(TAG, "that hook is for debuggable builds")
            return
        }
        val parts = cmd.split(':')
        when (parts.firstOrNull()) {
            "stress" -> stress(parts.getOrNull(1)?.toIntOrNull() ?: 50, parts.getOrNull(2) ?: "example.com", viaApp = false)
            "stressapp" -> stress(parts.getOrNull(1)?.toIntOrNull() ?: 50, parts.getOrNull(2) ?: "example.com", viaApp = true)
            "notify" -> host.debugSampleNotification()
            "liveupdate" -> host.debugSampleLiveUpdate()
            "airingtest" -> host.debugSampleAiringAlert()
            "errors" -> host.debugSampleErrors()
            "tiovideos" -> tioVideos(parts.getOrNull(1) ?: "frieren", host)
            "play" -> host.debugPlayUrl(cmd.removePrefix("play:"))
            else -> Log.w(TAG, "unknown command $cmd")
        }
    }

    /**
     * `tiovideos:title` walks the Torrentio add-on as far as the version list and no further: search,
     * the first title, its first episode, `videos`. It never asks for a video address, so no torrent starts.
     */
    private fun tioVideos(query: String, host: MainActivity) {
        Thread {
            val route = TorrentioRoute.of(host)
            val src = 7_340_000_001L
            val (items, _, e1) = route.feed(src, 2, query, 1)
            val first = org.json.JSONArray(items).optJSONObject(0)
            if (first == null) { Log.i(TAG, "tiovideos: no title ($e1)"); return@Thread }
            val eps = org.json.JSONArray(route.chapters(src, first.getString("url")).first)
            val ep = eps.optJSONObject(eps.length() - 1)
            if (ep == null) { Log.i(TAG, "tiovideos: no episodes"); return@Thread }
            val (vids, e2) = route.videos(src, ep.getString("url"))
            val servers = org.json.JSONArray(vids)
            val list = servers.optJSONObject(0)?.optJSONArray("videos")
            val titles = (0 until minOf(3, list?.length() ?: 0)).joinToString(" | ") { list!!.getJSONObject(it).optString("title") }
            Log.i(TAG, "tiovideos: ${eps.length()} episodes; videos answered with ${list?.length() ?: 0} versions, first: $titles (error='$e2')")
        }.start()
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
