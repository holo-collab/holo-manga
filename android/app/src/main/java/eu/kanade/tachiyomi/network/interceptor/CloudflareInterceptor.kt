package eu.kanade.tachiyomi.network.interceptor

import android.content.Context
import eu.kanade.tachiyomi.network.AndroidCookieJar
import okhttp3.Interceptor
import okhttp3.Response
import java.io.IOException

/**
 * Matches Mihon's `eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor`
 * which extensions like MangaDex check for in `network.client.interceptors`.
 */
class CloudflareInterceptor(
    private val context: Context,
    private val cookieJar: AndroidCookieJar,
    private val defaultUserAgentProvider: () -> String,
) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val response = chain.proceed(chain.request())
        val code = response.code
        val server = response.header("Server").orEmpty()
        if ((code == 403 || code == 503) &&
            (server.contains("cloudflare", ignoreCase = true) || response.header("cf-mitigated") != null)
        ) {
            response.close()
            throw IOException("Cloudflare protection ($code) — tap WEB to verify")
        }
        return response
    }
}
