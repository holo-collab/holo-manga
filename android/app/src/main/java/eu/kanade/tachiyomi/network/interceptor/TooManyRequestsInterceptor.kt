package eu.kanade.tachiyomi.network.interceptor

import android.util.Log
import okhttp3.Interceptor
import okhttp3.Response
import java.io.IOException

/**
 * When a site answers "too many requests" (429), waits as long as it asks
 * (a couple of seconds if it does not say, never more than 10) and tries
 * again, up to three times, instead of handing the refusal to the extension.
 */
class TooManyRequestsInterceptor : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        var response = chain.proceed(chain.request())
        var tries = 0
        while (response.code == 429 && tries < 3) {
            val asked = response.header("Retry-After")?.trim()?.toLongOrNull()
            val waitS = (asked ?: (2L shl tries)).coerceIn(1, 10)
            Log.i("HoloMangaExt", "${chain.request().url.host} says too many requests; trying again in ${waitS}s")
            response.close()
            try {
                Thread.sleep(waitS * 1000)
            } catch (e: InterruptedException) {
                throw IOException("Canceled while waiting for ${chain.request().url.host}")
            }
            tries++
            response = chain.proceed(chain.request())
        }
        if (response.code >= 400) {
            Log.i("HoloMangaExt", "${chain.request().url.host} answered ${response.code}")
        }
        return response
    }
}
