package dev.mangareader.app

import okhttp3.Dns
import okhttp3.HttpUrl.Companion.toHttpUrl
import java.net.InetAddress
import java.net.UnknownHostException
import java.util.concurrent.ConcurrentHashMap

/** When the app asks a secure lookup service for a site's address. */
enum class SecureDnsMode(val id: Int) {
    OFF(0),
    FALLBACK(1),
    ALWAYS(2),
    ;

    companion object {
        fun of(id: Int): SecureDnsMode = entries.firstOrNull { it.id == id } ?: FALLBACK
    }
}

/** The lookup services on offer. They are reached by their fixed address, so reaching them needs no name lookup. */
enum class SecureDnsProvider(val id: Int, val url: String) {
    CLOUDFLARE(0, "https://1.1.1.1/dns-query"),
    GOOGLE(1, "https://8.8.8.8/dns-query"),
    QUAD9(2, "https://9.9.9.9/dns-query"),
    ;

    companion object {
        fun of(id: Int): SecureDnsProvider = entries.firstOrNull { it.id == id } ?: CLOUDFLARE
    }
}

/**
 * Looks a name up with the phone's own lookup first. When that fails (or never, or always
 * not, as the setting says) it asks a secure lookup service instead. Good answers are kept
 * for [ttlMs], and one name is only ever looked up by one caller at a time, so 200 titles on
 * one site cost one lookup. The connection itself still uses the real host name, so the
 * certificate check is untouched: this only supplies addresses.
 */
class FallbackDns(
    private val mode: () -> SecureDnsMode,
    private val system: Dns,
    private val secure: () -> Dns,
    private val now: () -> Long = System::currentTimeMillis,
    private val pause: (Long) -> Unit = { Thread.sleep(it) },
    private val ttlMs: Long = 10 * 60_000L,
    private val retryPauseMs: Long = 600L,
    private val onSecureUsed: (String) -> Unit = {},
) : Dns {
    private class Entry(val addrs: List<InetAddress>, val at: Long, val mode: SecureDnsMode, val secure: Boolean)

    private val cache = ConcurrentHashMap<String, Entry>()
    private val locks = ConcurrentHashMap<String, Any>()
    private val distrusted = ConcurrentHashMap<String, Long>()

    fun clear() { cache.clear(); distrusted.clear() }

    /**
     * Called when a connection to an address this lookup gave was refused. Some carriers answer
     * the phone's own lookup with the address of a block page, so the lookup "works" and the
     * secure one is never asked. In "On failure" mode this makes the next lookup of [host] ask
     * the secure service first (the phone's own answer stays the fallback). Returns true when
     * that changes anything, so the caller can try once more.
     */
    fun distrust(host: String): Boolean {
        if (mode() != SecureDnsMode.FALLBACK) return false
        val e = cache[host]
        if (e != null && e.secure) return false
        if (distrusted[host]?.let { now() - it < ttlMs } == true) return false
        distrusted[host] = now()
        cache.remove(host)
        return true
    }

    /**
     * Rotates the cached address list for [host] so its current leading IP moves to the back.
     * Used after a read timeout on a multi-address host (like Cloudflare anycast) where TCP/TLS
     * connected fast to one stalled edge IP and OkHttp would otherwise keep picking it first.
     */
    fun demoteFirst(host: String): Boolean {
        val seen = cache[host] ?: return false
        if (seen.addrs.size <= 1) return false
        synchronized(locks.computeIfAbsent(host) { Any() }) {
            val latest = cache[host] ?: return false
            if (latest !== seen || latest.addrs.size <= 1) return false
            val rotated = latest.addrs.drop(1) + latest.addrs.first()
            cache[host] = Entry(rotated, latest.at, latest.mode, latest.secure)
            return true
        }
    }

    override fun lookup(hostname: String): List<InetAddress> {
        val m = mode()
        cache[hostname]?.let { if (it.mode == m && now() - it.at < ttlMs) return it.addrs }
        synchronized(locks.computeIfAbsent(hostname) { Any() }) {
            // Another caller may have answered while this one waited.
            cache[hostname]?.let { if (it.mode == m && now() - it.at < ttlMs) return it.addrs }
            val wary = m == SecureDnsMode.FALLBACK && distrusted[hostname]?.let { now() - it < ttlMs } == true
            val found = resolve(hostname, m, wary)
            cache[hostname] = Entry(found.first, now(), m, found.second)
            return found.first
        }
    }

    /** The addresses, and whether the secure service gave them. */
    private fun resolve(host: String, m: SecureDnsMode, wary: Boolean): Pair<List<InetAddress>, Boolean> {
        var firstError: UnknownHostException? = null
        // One more try after a short pause: a lookup that fails once often works a moment later.
        for (round in 0..1) {
            if (round == 1) pause(retryPauseMs)
            try {
                return when (m) {
                    SecureDnsMode.ALWAYS -> viaSecure(host) to true
                    SecureDnsMode.OFF -> system.lookup(host) to false
                    SecureDnsMode.FALLBACK ->
                        if (wary) {
                            try {
                                viaSecure(host) to true
                            } catch (e: UnknownHostException) {
                                firstError = firstError ?: e
                                system.lookup(host) to false
                            }
                        } else try {
                            system.lookup(host) to false
                        } catch (e: UnknownHostException) {
                            firstError = firstError ?: e
                            viaSecure(host) to true
                        }
                }
            } catch (e: UnknownHostException) {
                firstError = firstError ?: e
            }
        }
        throw firstError ?: UnknownHostException("Unable to resolve host \"$host\"")
    }

    private fun viaSecure(host: String): List<InetAddress> {
        val list = try {
            secure().lookup(host)
        } catch (e: UnknownHostException) {
            throw e
        } catch (e: Exception) {
            throw UnknownHostException("Unable to resolve host \"$host\": the secure lookup failed (${e.message})")
        }
        if (list.isEmpty()) throw UnknownHostException("Unable to resolve host \"$host\": no address")
        onSecureUsed(host)
        return list
    }
}

/**
 * When a connection is refused (not a timeout, not a site answer), the address the phone's own
 * lookup gave may be a carrier block page. Tell the lookup, and try the same request once more.
 */
class DnsDistrustInterceptor(private val dns: FallbackDns) : okhttp3.Interceptor {
    override fun intercept(chain: okhttp3.Interceptor.Chain): okhttp3.Response {
        try {
            return chain.proceed(chain.request())
        } catch (e: java.io.IOException) {
            // A refused connection, or a certificate / handshake error (a block page answers with its own certificate).
            if (!shouldDistrust(e) || !dns.distrust(chain.request().url.host)) throw e
            runCatching { android.util.Log.i("HoloDns", "${chain.request().url.host}: ${e.javaClass.simpleName}, asking the secure lookup") }
            return chain.proceed(chain.request())
        }
    }

    companion object {
        fun shouldDistrust(e: java.io.IOException): Boolean =
            e is java.net.ConnectException || e is javax.net.ssl.SSLPeerUnverifiedException || e is javax.net.ssl.SSLHandshakeException
    }
}

/** The app-wide lookup: the setting, the provider, and the debug switch. */
object SecureDns {
    @Volatile var mode: SecureDnsMode = SecureDnsMode.FALLBACK
    @Volatile var provider: SecureDnsProvider = SecureDnsProvider.CLOUDFLARE
    @Volatile private var debugFile: java.io.File? = null

    /** Names the secure service answered for, newest last (a debug aid; capped). */
    val secureAnswers = java.util.Collections.synchronizedList(ArrayList<String>())

    fun init(ctx: android.content.Context) {
        if (debugFile == null) {
            debugFile = ctx.getExternalFilesDir(null)?.let { java.io.File(it, "debug_fail_dns") }
            val p = ctx.getSharedPreferences("secure_dns", android.content.Context.MODE_PRIVATE)
            mode = SecureDnsMode.of(p.getInt("mode", SecureDnsMode.FALLBACK.id))
            provider = SecureDnsProvider.of(p.getInt("provider", 0))
            prefs = p
        }
    }

    @Volatile private var prefs: android.content.SharedPreferences? = null

    fun set(newMode: SecureDnsMode, newProvider: SecureDnsProvider) {
        mode = newMode
        provider = newProvider
        dns.clear()
        prefs?.edit()?.putInt("mode", newMode.id)?.putInt("provider", newProvider.id)?.apply()
    }

    private val secureClients = ConcurrentHashMap<SecureDnsProvider, Dns>()

    private fun secureFor(p: SecureDnsProvider): Dns = secureClients.computeIfAbsent(p) {
        val client = okhttp3.OkHttpClient.Builder()
            .connectTimeout(6, java.util.concurrent.TimeUnit.SECONDS)
            .readTimeout(6, java.util.concurrent.TimeUnit.SECONDS)
            .build()
        okhttp3.dnsoverhttps.DnsOverHttps.Builder()
            .client(client)
            .url(it.url.toHttpUrl())
            .includeIPv6(true)
            .build()
    }

    /** Debug only: a file in the app's own folder lists names whose system lookup must fail ("*" = all). */
    private val systemLookup = Dns { host ->
        val f = debugFile
        if (f != null && f.exists()) {
            val names = runCatching { f.readLines().map { it.trim() }.filter { it.isNotEmpty() } }.getOrDefault(emptyList())
            if ("*" in names || host in names) {
                throw UnknownHostException("Unable to resolve host \"$host\": No address associated with hostname")
            }
        }
        Dns.SYSTEM.lookup(host)
    }

    val dns = FallbackDns(
        mode = { mode },
        system = systemLookup,
        secure = { secureFor(provider) },
        onSecureUsed = { h -> android.util.Log.i("HoloDns", "secure lookup answered for $h via ${provider.name}"); secureAnswers.add(h); while (secureAnswers.size > 50) secureAnswers.removeAt(0) },
    )
}
