package eu.kanade.tachiyomi.network

import android.content.Context
import eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor
import eu.kanade.tachiyomi.network.interceptor.TooManyRequestsInterceptor
import eu.kanade.tachiyomi.network.interceptor.UncaughtExceptionInterceptor
import eu.kanade.tachiyomi.network.interceptor.UserAgentInterceptor
import okhttp3.Cache
import okhttp3.OkHttpClient
import okhttp3.brotli.BrotliInterceptor
import java.io.File
import java.util.concurrent.TimeUnit

const val DEFAULT_USER_AGENT =
    "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Mobile Safari/537.36"

class NetworkHelper(private val context: Context) {
    val cookieJar = AndroidCookieJar()

    fun defaultUserAgentProvider(): String = DEFAULT_USER_AGENT

    val client: OkHttpClient by lazy {
        val builder = OkHttpClient.Builder()
            .cookieJar(cookieJar)
            .connectTimeout(30, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .callTimeout(2, TimeUnit.MINUTES)
            .cache(Cache(File(context.cacheDir, "network_cache"), 16L * 1024 * 1024))
            .dns(EncryptedDns.dns)
            .addInterceptor(UncaughtExceptionInterceptor())
            .addInterceptor(UserAgentInterceptor(::defaultUserAgentProvider))
            .addInterceptor(CloudflareInterceptor(context, cookieJar, ::defaultUserAgentProvider, personCanTick = true))
            .addInterceptor(TooManyRequestsInterceptor())
        holo.Net.build(builder)
    }

    /**
     * Mihon extensions read `network.cloudflareClient` (or `network.client`).
     * Uses the same shared AndroidCookieJar so cookies solved via WebView apply immediately.
     */
    @Deprecated("The regular client handles Cloudflare cookies via AndroidCookieJar", ReplaceWith("client"))
    val cloudflareClient: OkHttpClient
        get() = client
}
