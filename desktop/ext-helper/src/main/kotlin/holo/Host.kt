package holo

import android.app.Application
import android.webkit.CookieManager
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import org.json.JSONObject
import java.io.PrintStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/** A Java-friendly callback for answers that come back from the desktop app. */
fun interface Done {
    fun done(value: String?)
}

/**
 * The helper's line to the desktop app. Requests come in on stdin, answers and
 * the helper's own questions (open this page in a browser, run this script) go out
 * on stdout, one JSON object per line. Anything an extension prints goes to stderr,
 * so it can't break a line.
 */
object Host {
    @JvmField val APP: Application = Application()

    /**
     * The browser identity a site's check was passed with, by host. A clearance cookie only
     * works with the identity it was earned with, so requests to that host are sent with it.
     */
    @JvmField val agentFor = SiteAgents(java.io.File(android.content.Context.dataDir(), "agents.json"))

    private val out: PrintStream = utf8Lines(java.io.FileOutputStream(java.io.FileDescriptor.out))
    private val nextCall = AtomicLong(1)
    private val waiting = ConcurrentHashMap<Long, (JSONObject) -> Unit>()

    init {
        // Log lines too, so names in any language reach the app's log intact.
        System.setErr(utf8Lines(java.io.FileOutputStream(java.io.FileDescriptor.err)))
        System.setOut(System.err)
        // Android sets this to its own HTTP client's identity; some extensions send it (The Library of Ohara).
        if (System.getProperty("http.agent") == null) {
            System.setProperty("http.agent", "Dalvik/2.1.0 (Linux; U; Android 15; Pixel 9 Build/AP4A.250105.002)")
        }
    }

    fun send(o: JSONObject) {
        val line = o.toString()
        synchronized(out) {
            out.println(line)
            out.flush()
        }
    }

    /** A short message for the person (an extension's Toast). */
    @JvmStatic fun notice(text: String) = send(JSONObject().put("event", "notice").put("text", text))

    private fun call(kind: String, body: JSONObject, answer: (JSONObject) -> Unit): Long {
        val id = nextCall.getAndIncrement()
        waiting[id] = answer
        send(body.put("call", kind).put("cid", id))
        return id
    }

    /** Asks the app [kind] and waits for its answer, at most [limitMs]; a missing answer comes back as "err". */
    @JvmStatic fun ask(kind: String, body: JSONObject, limitMs: Long): JSONObject {
        val box = java.util.concurrent.ArrayBlockingQueue<JSONObject>(1)
        val id = call(kind, body) { box.add(it) }
        return box.poll(limitMs, java.util.concurrent.TimeUnit.MILLISECONDS) ?: run {
            waiting.remove(id)
            JSONObject().put("err", "the app didn't answer within ${limitMs / 1000} s")
        }
    }

    /** The app's answer to one of [call]'s questions. */
    fun reply(o: JSONObject) {
        waiting.remove(o.getLong("reply"))?.invoke(o)
    }

    /**
     * Asks the app to open [url] in a real browser engine. Its answer carries the cookies
     * the page ended with, which go into the shared store before [done] hears the final address.
     */
    @JvmStatic fun openPage(url: String, headers: Map<String, String>, userAgent: String, done: Done) {
        val body = JSONObject().put("url", url).put("headers", JSONObject(headers)).put("ua", userAgent)
        call("page", body) { ans ->
            val cookies = ans.optJSONArray("cookies")
            if (cookies != null) {
                for (i in 0 until cookies.length()) {
                    val c = cookies.getJSONObject(i)
                    CookieManager.getInstance().setCookie(c.getString("url"), c.getString("set"))
                }
            }
            val err = ans.optString("err")
            if (err.isNotEmpty()) System.err.println("W/Host: page $url: $err")
            val ua = ans.optString("ua")
            val host = url.toHttpUrlOrNull()?.host
            if (err.isEmpty() && ua.isNotEmpty() && host != null) agentFor.put(host, ua)
            done.done(ans.optString("url", url))
        }
    }

    /** Asks the app to run a script in its browser engine; [done] gets the result as JSON text. */
    @JvmStatic fun runScript(script: String, done: Done) {
        call("script", JSONObject().put("script", script)) { ans ->
            done.done(if (ans.has("value")) ans.getString("value") else null)
        }
    }
}

/**
 * Lines of text in UTF-8, the app's encoding. Java's default for these streams follows the
 * computer, and on Windows that turns Japanese, Korean and Chinese into "?".
 */
fun utf8Lines(stream: java.io.OutputStream): PrintStream =
    PrintStream(java.io.BufferedOutputStream(stream), true, Charsets.UTF_8)
