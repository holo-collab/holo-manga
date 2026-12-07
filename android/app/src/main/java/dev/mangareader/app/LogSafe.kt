package dev.mangareader.app

import org.json.JSONObject

/** What may be written to the log about the add-on: never its secret address or the person's link. */
object LogSafe {
    /** An address with everything after the host left out. */
    fun address(url: String): String {
        val scheme = url.substringBefore("://", "")
        val rest = url.substringAfter("://", url)
        val host = rest.substringBefore('/').substringBefore('?').substringAfterLast('@')
        return if (scheme.isEmpty()) "(an address)" else "$scheme://$host/..."
    }

    /** The names of the settings that were sent, with none of their values. */
    fun settingsKeys(json: String): String = try {
        JSONObject(json).keys().asSequence().sorted().joinToString(", ")
    } catch (_: Exception) {
        "(not readable)"
    }

    /** What the add-on's start line said, without its secret. */
    fun started(port: Int, version: String): String = "port=$port version=$version"
}
