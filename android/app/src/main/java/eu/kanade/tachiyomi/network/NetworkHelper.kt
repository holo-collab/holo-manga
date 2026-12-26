package eu.kanade.tachiyomi.network

import android.content.Context
import android.util.Log
import eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor
import eu.kanade.tachiyomi.network.interceptor.TimeoutRetryInterceptor
import eu.kanade.tachiyomi.network.interceptor.TooManyRequestsInterceptor
import eu.kanade.tachiyomi.network.interceptor.UncaughtExceptionInterceptor
import eu.kanade.tachiyomi.network.interceptor.UserAgentInterceptor
import okhttp3.Cache
import okhttp3.ConnectionPool
import okhttp3.CookieJar
import okhttp3.OkHttpClient
import okhttp3.brotli.BrotliInterceptor
import java.io.File
import java.util.concurrent.TimeUnit

const val DEFAULT_USER_AGENT =
    "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Mobile Safari/537.36"

class NetworkHelper(private val context: Context) {
    init {
        dev.mangareader.app.SecureDns.init(context)
    }

    val cookieJar = AndroidCookieJar()
    private val connectionPool = ConnectionPool(20, 5, TimeUnit.MINUTES)

    private val systemUserAgent: String by lazy {
        val ua = runCatching { android.webkit.WebSettings.getDefaultUserAgent(context) }
            .getOrNull()
            ?.takeIf { it.isNotBlank() }
            ?: DEFAULT_USER_AGENT
        Log.i("HoloMangaExt", "NetworkHelper UA: $ua")
        ua
    }

    fun defaultUserAgentProvider(): String = systemUserAgent

    val client: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .cookieJar(cookieJar)
            .connectionPool(connectionPool)
            .dns(dev.mangareader.app.SecureDns.dns)
            .fastFallback(true)
            .connectTimeout(30, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .callTimeout(2, TimeUnit.MINUTES)
            .cache(Cache(File(context.cacheDir, "network_cache"), 16L * 1024 * 1024))
            .addInterceptor(UncaughtExceptionInterceptor())
            .addInterceptor(dev.mangareader.app.DnsDistrustInterceptor(dev.mangareader.app.SecureDns.dns))
            .addInterceptor(BrotliInterceptor)
            .addInterceptor(UserAgentInterceptor(::defaultUserAgentProvider))
            .addInterceptor(
                TimeoutRetryInterceptor(
                    evictConnections = {},
                    demoteHost = { host -> dev.mangareader.app.SecureDns.dns.demoteFirst(host) },
                    onRetry = { host, attempt, nextTimeoutMs, rotated ->
                        val step = if (rotated) "rotated DNS" else "retrying"
                        Log.i(
                            "HoloMangaExt",
                            "$host timed out; $step (attempt $attempt, ${nextTimeoutMs / 1000}s budget)",
                        )
                    },
                ),
            )
            .addInterceptor(CloudflareInterceptor(context, cookieJar, ::defaultUserAgentProvider))
            .addInterceptor(TooManyRequestsInterceptor())
            .build()
    }

    /**
     * Clean HTTP/2 client for in-process JS extensions (`holo-ext-js`): shares the same
     * ConnectionPool, Secure DNS, and Brotli support without AndroidCookieJar WebView IPC
     * or blocking Cloudflare/retry interceptors that would stall the single-threaded JS VM.
     */
    val jsClient: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .cookieJar(CookieJar.NO_COOKIES)
            .connectionPool(connectionPool)
            .dns(dev.mangareader.app.SecureDns.dns)
            .fastFallback(true)
            .followRedirects(false)
            .followSslRedirects(false)
            .connectTimeout(25, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .callTimeout(45, TimeUnit.SECONDS)
            .addInterceptor(UncaughtExceptionInterceptor())
            .addInterceptor(dev.mangareader.app.DnsDistrustInterceptor(dev.mangareader.app.SecureDns.dns))
            .addInterceptor(BrotliInterceptor)
            .build()
    }

    /**
     * Mihon extensions read `network.cloudflareClient` (or `network.client`).
     * Uses the same shared AndroidCookieJar so cookies solved via WebView apply immediately.
     */
    @Deprecated("The regular client handles Cloudflare cookies via AndroidCookieJar", ReplaceWith("client"))
    val cloudflareClient: OkHttpClient
        get() = client
}
