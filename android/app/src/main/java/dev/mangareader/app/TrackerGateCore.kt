package dev.mangareader.app

import okhttp3.Headers.Companion.toHeaders
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/**
 * What a self-hosted server's tracker update does with a source's own connection, shared by the
 * phone and the desktop helper. Nothing here logs: addresses and headers carry keys.
 */
object TrackerGateCore {
    /** The words Rust expects when the extension is not there (same text as `EXTENSION_MISSING`). */
    const val NOT_AVAILABLE = "extension not available"

    /** A whole request, from start to last byte. */
    const val LIMIT_S = 30L

    /** Where an extension keeps its own settings. */
    fun prefsName(sourceId: Long) = "source_$sourceId"

    fun limited(c: OkHttpClient): OkHttpClient = c.newBuilder().callTimeout(LIMIT_S, TimeUnit.SECONDS).build()

    /**
     * Sends one request with [client] and answers `{"status","retry_after","body"}`, or `{"error"}`.
     * A missing [client] is `extension not available`; any other trouble is a fixed sentence with
     * no address in it.
     */
    fun answer(client: OkHttpClient?, method: String, url: String, headersJson: String, body: String?): String {
        if (client == null) return JSONObject().put("error", NOT_AVAILABLE).toString()
        return try {
            val h = JSONObject(headersJson)
            val map = h.keys().asSequence().associateWith { h.getString(it) }
            val type = map.entries.firstOrNull { it.key.equals("Content-Type", true) }?.value?.toMediaTypeOrNull()
            val rest = map.filterKeys { !it.equals("Content-Type", true) }
            val sends = method != "GET" && method != "HEAD"
            val req = Request.Builder().url(url).headers(rest.toHeaders())
                .method(method, if (sends) (body ?: "").toRequestBody(type) else null).build()
            limited(client).newCall(req).execute().use { r ->
                JSONObject()
                    .put("status", r.code)
                    .put("retry_after", r.header("Retry-After")?.trim()?.toLongOrNull() ?: JSONObject.NULL)
                    .put("body", r.body.string())
                    .toString()
            }
        } catch (t: Throwable) {
            JSONObject().put("error", "could not reach the server").toString()
        }
    }

    /** One saved setting, null when there is none (or no source). */
    fun setting(read: ((String) -> String?)?, key: String): String? = read?.invoke(key)?.takeIf { it.isNotEmpty() }
}
