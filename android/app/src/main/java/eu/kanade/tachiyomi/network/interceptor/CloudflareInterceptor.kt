package eu.kanade.tachiyomi.network.interceptor

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import eu.kanade.tachiyomi.network.AndroidCookieJar
import okhttp3.Cookie
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Interceptor
import okhttp3.Request
import okhttp3.Response
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Matches Mihon's `eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor`
 * (extensions like MangaDex look for it in `network.client.interceptors`).
 *
 * When a site answers with Cloudflare's check page, the page is opened in a hidden
 * WebView with the same User-Agent; Cloudflare's script runs there and sets a
 * `cf_clearance` cookie in the shared cookie store, and the request is sent again.
 * Only one check runs per site at a time; a check that needs a person (a tick box)
 * times out and the caller is told to tap WEB. A hidden page that is still a check after a few
 * seconds, or that shows a tick box or a refusal, is given up on at once; the other requests for
 * that site then fail the same way for a minute instead of each waiting their own turn.
 */
class CloudflareInterceptor(
    private val context: Context,
    private val cookieJar: AndroidCookieJar,
    private val defaultUserAgentProvider: () -> String,
    /** True where the check page is shown to the person (the desktop window); false for the hidden page on the phone. */
    private val personCanTick: Boolean = false,
) : Interceptor {
    private val main = Handler(Looper.getMainLooper())

    override fun intercept(chain: Interceptor.Chain): Response {
        val rawRequest = chain.request()
        val skipWebView = rawRequest.header(NO_WEBVIEW_HEADER) != null
        val request = if (skipWebView) rawRequest.newBuilder().removeHeader(NO_WEBVIEW_HEADER).build() else rawRequest
        val response = chain.proceed(request)
        if (skipWebView || !isChallenge(response)) return response
        val code = response.code
        response.close()
        runCatching { onCloudflareHost?.invoke(request.url.host) }
        // Never block the main thread waiting on a WebView that needs that same thread.
        if (Looper.myLooper() == Looper.getMainLooper()) {
            throw IOException(CheckRules.error(code))
        }
        val host = request.url.host
        // A check on this site just failed: the others waiting on it fail the same way, at once.
        if (!personCanTick && failedChecks.recent(host, System.currentTimeMillis())) throw IOException(CheckRules.error(code))
        val lock = synchronized(hostLocks) { hostLocks.getOrPut(host) { java.util.concurrent.locks.ReentrantLock() } }
        if (!lock.tryLock(TIMEOUT_MS, TimeUnit.MILLISECONDS)) throw IOException(CheckRules.error(code))
        try {
            // Another request may have solved this site while we waited.
            val retry = chain.proceed(request)
            if (!isChallenge(retry)) return retry
            retry.close()
            if (!personCanTick && failedChecks.recent(host, System.currentTimeMillis())) throw IOException(CheckRules.error(code))
            val old = clearance(request)
            val verdict = solveInWebView(request, old)
            if (verdict == null) {
                failedChecks.passed(host)
            } else {
                if (!personCanTick) {
                    val cooldown = if (verdict == CheckRules.Verdict.BLOCKED) {
                        CheckRules.BLOCKED_TTL_MS
                    } else {
                        CheckRules.FAILED_TTL_MS
                    }
                    failedChecks.failed(host, System.currentTimeMillis(), cooldown)
                }
                throw IOException(CheckRules.error(code))
            }
        } finally {
            lock.unlock()
        }
        val again = chain.proceed(request)
        if (!personCanTick && isChallenge(again)) {
            // Still refused after the page was let in: say so now, and answer the waiting requests the same way.
            val c = again.code
            again.close()
            failedChecks.failed(host, System.currentTimeMillis())
            throw IOException(CheckRules.error(c))
        }
        return again
    }

    private fun isChallenge(r: Response): Boolean {
        val server = r.header("Server")
        val cfMitigated = r.header("cf-mitigated")
        val contentType = r.header("Content-Type")
        val shouldPeek = r.code in listOf(200, 403, 503) &&
            (contentType.isNullOrBlank() || contentType.contains("html", ignoreCase = true))
        val bodyPrefix = if (shouldPeek) runCatching { r.peekBody(16_384).string() }.getOrNull() else null
        return CheckRules.isChallenge(
            code = r.code,
            server = server,
            cfMitigated = cfMitigated,
            path = r.request.url.encodedPath,
            contentType = contentType,
            bodyPrefix = bodyPrefix,
        )
    }

    private fun clearance(request: Request): Cookie? =
        cookieJar.get(request.url).firstOrNull {
            it.name.equals("cf_clearance", ignoreCase = true) ||
                it.name.equals("MD-Edge-ID", ignoreCase = true)
        }

    @SuppressLint("SetJavaScriptEnabled")
    private fun solveInWebView(request: Request, old: Cookie?): CheckRules.Verdict? {
        val latch = CountDownLatch(1)
        var solved = false
        var webView: WebView? = null
        val pageTitle = java.util.concurrent.atomic.AtomicReference<String?>(null)
        val pageText = java.util.concurrent.atomic.AtomicReference<String?>(null)
        val url = request.url.toString()
        val headers = request.headers.toMultimap()
            .filterKeys { !it.equals("cookie", true) && !it.equals("user-agent", true) }
            .mapValues { it.value.firstOrNull().orEmpty() }
        val ua = request.header("User-Agent") ?: defaultUserAgentProvider()
        main.post {
            try {
                val wv = WebView(context)
                webView = wv
                wv.settings.javaScriptEnabled = true
                wv.settings.domStorageEnabled = true
                wv.settings.databaseEnabled = true
                CookieManager.getInstance().setAcceptCookie(true)
                CookieManager.getInstance().setAcceptThirdPartyCookies(wv, true)
                if (wv.settings.userAgentString != ua) {
                    wv.settings.userAgentString = ua
                }
                wv.webViewClient = object : WebViewClient() {
                    override fun onPageFinished(view: WebView, finishedUrl: String) {
                        val now = clearance(request)
                        if (now != null && now != old) {
                            solved = true
                            latch.countDown()
                        }
                    }

                    override fun onReceivedHttpError(view: WebView, req: WebResourceRequest, resp: WebResourceResponse) {
                        // A main-page error that isn't the check page means there is nothing to solve.
                        if (req.isForMainFrame && resp.statusCode !in listOf(403, 503)) latch.countDown()
                    }
                }
                wv.loadUrl(url, headers)
            } catch (e: Throwable) {
                Log.e(TAG, "Cloudflare WebView failed to start", e)
                latch.countDown()
            }
        }
        // Poll the cookie too: some check pages set it without another page load.
        val started = System.currentTimeMillis()
        val deadline = started + TIMEOUT_MS
        var verdict = CheckRules.Verdict.WAIT
        while (!solved && System.currentTimeMillis() < deadline) {
            if (latch.await(500, TimeUnit.MILLISECONDS)) break
            val now = clearance(request)
            if (now != null && now != old) solved = true
            if (!solved && !personCanTick) {
                // A hidden page cannot be ticked: when it says it needs a person (or that the site
                // refused it) there is nothing left to wait for.
                main.post {
                    webView?.let { w ->
                        pageTitle.set(w.title)
                        w.evaluateJavascript("(function(){return document.body?document.body.innerText:''})()") { pageText.set(CheckRules.fromScript(it)) }
                    }
                }
                verdict = CheckRules.verdict(pageTitle.get(), pageText.get(), System.currentTimeMillis() - started)
                if (verdict == CheckRules.Verdict.LOADED) {
                    // The page opened without a check: the request is sent again below with any cookies it left.
                    solved = true
                    break
                }
                if (verdict != CheckRules.Verdict.WAIT) break
            }
        }
        if (solved) {
            runCatching { CookieManager.getInstance().flush() }
        }
        main.post {
            webView?.run {
                stopLoading()
                onPause()
                loadUrl("about:blank")
                clearHistory()
                removeAllViews()
                destroy()
            }
        }
        Log.i(TAG, "Cloudflare check for ${request.url.host}: ${if (solved) "passed" else "not passed"}${if (verdict != CheckRules.Verdict.WAIT) " ($verdict after ${System.currentTimeMillis() - started} ms)" else ""}")
        return if (solved) null else verdict
    }

    companion object {
        const val NO_WEBVIEW_HEADER = "X-Holo-No-CF-WebView"
        private const val TAG = "HoloMangaExt"
        private const val TIMEOUT_MS = 30_000L
        private val hostLocks = HashMap<String, java.util.concurrent.locks.ReentrantLock>()
        private val failedChecks = FailedChecks()
        @Volatile
        var onCloudflareHost: ((String) -> Unit)? = null

        fun hasFailedCheck(url: String): Boolean {
            val host = url.toHttpUrlOrNull()?.host ?: return false
            return failedChecks.recent(host, System.currentTimeMillis())
        }

        fun clearFailedCheck(url: String) {
            val host = url.toHttpUrlOrNull()?.host ?: return
            failedChecks.passed(host)
        }
    }
}
