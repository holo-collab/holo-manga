package eu.kanade.tachiyomi.network

import android.webkit.CookieManager
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl

/**
 * Shares cookies seamlessly between OkHttp (Mihon extensions) and Android WebView
 * so Cloudflare challenges solved in WebView immediately apply to extensions!
 */
class AndroidCookieJar : CookieJar {
    private val manager: CookieManager? by lazy {
        try {
            CookieManager.getInstance()
        } catch (_: Throwable) {
            null
        }
    }

    override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
        val m = manager ?: return
        val urlStr = url.toString()
        for (c in cookies) {
            m.setCookie(urlStr, c.toString())
        }
    }

    override fun loadForRequest(url: HttpUrl): List<Cookie> {
        return get(url)
    }

    fun get(url: HttpUrl): List<Cookie> {
        val m = manager ?: return emptyList()
        val raw = m.getCookie(url.toString()) ?: return emptyList()
        if (raw.isBlank()) return emptyList()
        return raw.split(";").mapNotNull { Cookie.parse(url, it.trim()) }
    }

    fun remove(url: HttpUrl, cookieNames: List<String>? = null, maxAge: Int = -1): Int {
        val m = manager ?: return 0
        val urlStr = url.toString()
        val existing = get(url)
        var removed = 0
        val parts = url.host.split('.')
        val domains = buildList {
            add(null)
            add(url.host)
            if (parts.size >= 2) {
                add(parts.takeLast(2).joinToString("."))
            }
        }
        val expiry = if (maxAge <= 0) "Expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0" else "Max-Age=$maxAge"
        for (c in existing) {
            if (cookieNames == null || c.name in cookieNames) {
                for (dom in domains) {
                    val domAttr = if (dom != null) "; Domain=$dom" else ""
                    m.setCookie(urlStr, "${c.name}=; Path=/; $expiry$domAttr")
                }
                removed++
            }
        }
        if (removed > 0) m.flush()
        return removed
    }

    fun removeAll() {
        manager?.removeAllCookies(null)
    }
}
