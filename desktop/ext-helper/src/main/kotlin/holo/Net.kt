package holo

import okhttp3.Interceptor
import okhttp3.OkHttpClient

/** Network set-up shared by the helper and the clients extensions build from it. */
object Net {
    /**
     * A site whose check was passed in the browser window gets that window's identity, which
     * its clearance cookie belongs to. It's the last step before a request leaves, so the
     * extension's own steps still see the identity it set (some only know phone browsers).
     */
    @JvmField val siteIdentity = Interceptor { chain ->
        val r = chain.request()
        val ua = Host.agentFor[r.url.host]
        val response = chain.proceed(if (ua != null) r.newBuilder().header("User-Agent", ua).build() else r)
        if (LOG) System.err.println("I/Net: ${r.method} ${r.url} -> ${response.code}${if (ua != null) " (window identity)" else ""}")
        response
    }

    /** Every request and its answer go to the log when the helper runs with -Dholo.netlog=1. */
    private val LOG = System.getProperty("holo.netlog") == "1"

    /** Builds [builder] with [siteIdentity] as its last step. Extensions' `build()` calls come here (see Convert.kt). */
    @JvmStatic fun build(builder: OkHttpClient.Builder): OkHttpClient {
        builder.networkInterceptors().removeAll { it === siteIdentity }
        builder.addNetworkInterceptor(siteIdentity)
        return builder.build()
    }
}
