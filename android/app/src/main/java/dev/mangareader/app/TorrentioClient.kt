package dev.mangareader.app

import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.Proxy
import java.net.URL
import java.net.URLEncoder

/**
 * Plain http to the running add-on at `http://127.0.0.1:{port}/{secret}`. Every answer is either
 * the body or the add-on's own sentence (`{"error":"..."}`) for the person.
 */
class TorrentioClient(private val base: String) {
    companion object {
        /** A little over the add-on's own 20 s for the sites, so its sentence arrives instead of ours. */
        const val CATALOGUE_MS = 25_000
        const val RESOLVE_MS = 100_000

        /** The player's close is short: it never keeps anyone waiting. */
        const val CLOSE_MS = 3_000
        const val NOT_ANSWERING = "The add-on is not answering. Try again."
    }

    private fun enc(s: String) = URLEncoder.encode(s, "UTF-8")

    fun get(path: String, query: List<Pair<String, String>> = emptyList(), timeoutMs: Int = CATALOGUE_MS): Result<String> {
        val q = if (query.isEmpty()) "" else "?" + query.joinToString("&") { "${enc(it.first)}=${enc(it.second)}" }
        return call("GET", "$base/$path$q", null, timeoutMs)
    }

    fun post(path: String, body: String, timeoutMs: Int = CATALOGUE_MS): Result<String> =
        call("POST", "$base/$path", body, timeoutMs)

    private fun call(method: String, url: String, body: String?, timeoutMs: Int): Result<String> {
        var c: HttpURLConnection? = null
        return try {
            // No proxy: this is the phone talking to itself.
            c = (URL(url).openConnection(Proxy.NO_PROXY) as HttpURLConnection).apply {
                requestMethod = method
                connectTimeout = 5_000
                readTimeout = timeoutMs
                if (body != null) {
                    doOutput = true
                    setRequestProperty("Content-Type", "application/json")
                    outputStream.use { it.write(body.toByteArray()) }
                }
            }
            val code = c.responseCode
            val text = (if (code in 200..299) c.inputStream else c.errorStream)?.use { it.readBytes().decodeToString() }.orEmpty()
            if (code in 200..299) {
                Result.success(text)
            } else {
                val said = try { JSONObject(text).optString("error") } catch (_: Exception) { "" }
                Result.failure(IOException(said.ifEmpty { "The add-on answered with an error ($code)." }))
            }
        } catch (e: IOException) {
            Result.failure(IOException(NOT_ANSWERING))
        } finally {
            c?.disconnect()
        }
    }

    /** Tells the add-on whether the connection is metered (mobile data). */
    fun network(metered: Boolean): Result<String> = post("network", JSONObject().put("metered", metered).toString())

    /** What the add-on says about a version being loaded (its `stats`). */
    fun stats(hash: String): Result<String> = get("stats", listOf("hash" to hash))

    /** The player closed: the add-on pauses its torrents. */
    fun close(): Result<String> = post("close", "{}", CLOSE_MS)

    /** Whether the add-on is allowed to work on mobile data, or null if it could not be asked. */
    fun mobileData(): Boolean? = get("settings").getOrNull()?.let {
        try { JSONObject(it).optBoolean("mobile_data", false) } catch (_: Exception) { null }
    }

    /** Sends the settings the app keeps (the four names of the add-on's `settings`). */
    fun setSettings(json: String): Result<String> = post("settings", json)

    /** Allows or forbids mobile data for the add-on (the Add-ons page's setting). */
    fun setMobileData(allowed: Boolean): Result<String> =
        post("settings", JSONObject().put("mobile_data", allowed).toString())
}
