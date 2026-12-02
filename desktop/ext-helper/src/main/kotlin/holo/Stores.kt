package holo

import okhttp3.Cookie
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.ConcurrentHashMap

/** Writes [text] to [file] through a temporary file, so a crash never leaves half a file. */
internal fun writeSafely(file: File, text: String) {
    file.parentFile?.mkdirs()
    val tmp = File(file.path + ".tmp")
    tmp.writeText(text)
    Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
}

/**
 * The cookies extensions and the browser window share, kept in [file] so a site's check
 * passed once is still passed after a restart. Session cookies stay in memory only.
 */
class CookieStore(private val file: File) {
    private val cookies = ArrayList<Cookie>()

    init {
        if (file.exists()) {
            try {
                val arr = JSONArray(file.readText())
                for (i in 0 until arr.length()) {
                    val o = arr.getJSONObject(i)
                    val url = o.getString("url").toHttpUrlOrNull() ?: continue
                    Cookie.parse(url, o.getString("set"))?.takeIf { it.expiresAt > System.currentTimeMillis() }?.let { cookies.add(it) }
                }
            } catch (e: Exception) {
                System.err.println("W/CookieStore: $file unreadable, starting empty: $e")
            }
        }
    }

    @Synchronized
    fun set(url: String, value: String) {
        val u = url.toHttpUrlOrNull() ?: return
        val c = Cookie.parse(u, value) ?: return
        cookies.removeIf { it.name == c.name && it.domain == c.domain && it.path == c.path }
        if (c.expiresAt > System.currentTimeMillis()) cookies.add(c)
        save()
    }

    /** The cookies for [url] as a `Cookie` header value, or null if there are none. */
    @Synchronized
    fun get(url: String): String? {
        val u = url.toHttpUrlOrNull() ?: return null
        val now = System.currentTimeMillis()
        cookies.removeIf { it.expiresAt <= now }
        return cookies.filter { it.matches(u) }.joinToString("; ") { "${it.name}=${it.value}" }.ifEmpty { null }
    }

    @Synchronized
    fun clear(sessionOnly: Boolean) {
        if (sessionOnly) cookies.removeIf { !it.persistent } else cookies.clear()
        save()
    }

    fun isEmpty(): Boolean = cookies.isEmpty()

    private fun save() {
        val arr = JSONArray()
        for (c in cookies) {
            if (!c.persistent) continue
            val scheme = if (c.secure) "https" else "http"
            arr.put(JSONObject().put("url", "$scheme://${c.domain}${c.path}").put("set", c.toString()))
        }
        try {
            writeSafely(file, arr.toString())
        } catch (e: Exception) {
            System.err.println("E/CookieStore: could not save $file: $e")
        }
    }
}

/**
 * The browser identity each site's check was passed with. A site's clearance cookie only
 * works with that identity, so requests to the site are sent with it (see NetworkHelper).
 */
class SiteAgents(private val file: File) {
    private val byHost = ConcurrentHashMap<String, String>()

    init {
        if (file.exists()) {
            try {
                val o = JSONObject(file.readText())
                for (k in o.keySet()) byHost[k] = o.getString(k)
            } catch (e: Exception) {
                System.err.println("W/SiteAgents: $file unreadable, starting empty: $e")
            }
        }
    }

    operator fun get(host: String): String? = byHost[host]

    @Synchronized
    fun put(host: String, agent: String) {
        if (byHost.put(host, agent) == agent) return
        try {
            writeSafely(file, JSONObject(byHost as Map<*, *>).toString())
        } catch (e: Exception) {
            System.err.println("E/SiteAgents: could not save $file: $e")
        }
    }
}
