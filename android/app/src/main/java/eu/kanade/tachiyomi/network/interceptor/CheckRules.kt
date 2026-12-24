package eu.kanade.tachiyomi.network.interceptor

import java.util.concurrent.ConcurrentHashMap

/**
 * The decisions of the site-check interceptor, kept apart from WebView and OkHttp so they can
 * be tested: whether a check page needs a person, and which sites just failed a check.
 */
object CheckRules {
    /** Page titles or words that mean a bot check is still showing (the desktop window uses the same list). */
    private val CHECKING = listOf("just a moment", "checking your browser", "ddos-guard", "attention required", "please wait", "performing security verification", "verify you are human", "browser verification", "checking that you're not a bot")

    /** Words that mean the site refused this device outright: no tick box, nothing to wait for. */
    private val BLOCKED = listOf("you have been blocked", "error 1020", "error 1006", "access denied")

    /** How long a hidden page gets to clear an automatic check before it is taken to need a person. */
    const val HIDDEN_LIMIT_MS = 8_000L

    /** Default cooldown after a failed check that may need user interaction. */
    const val FAILED_TTL_MS = 60_000L

    /** Longer cooldown after a hard site refusal (`BLOCKED`) to avoid spawning hidden WebViews. */
    const val BLOCKED_TTL_MS = 10 * 60_000L

    enum class Verdict { WAIT, NEEDS_PERSON, BLOCKED, LOADED }

    /**
     * What a hidden check page says about itself [elapsedMs] after it started: a refusal is final
     * at once; a page that is still a check after [HIDDEN_LIMIT_MS] (or that shows a tick box) needs
     * a person, which a hidden page cannot be; a page with text that is no check at all was let in
     * (nothing to wait for: the request is sent again with whatever cookies the page left); an
     * empty page keeps waiting.
     */
    fun verdict(title: String?, text: String?, elapsedMs: Long): Verdict {
        val all = (title.orEmpty() + "\n" + text.orEmpty()).lowercase()
        if (BLOCKED.any { all.contains(it) }) return Verdict.BLOCKED
        val checking = CHECKING.any { all.contains(it) }
        if (checking && (all.contains("verify you are human") || elapsedMs >= HIDDEN_LIMIT_MS)) return Verdict.NEEDS_PERSON
        if (!checking && !text.isNullOrBlank()) return Verdict.LOADED
        return Verdict.WAIT
    }

    /** What `WebView.evaluateJavascript` returns for a string (JSON text, or "null") as plain text. */
    fun fromScript(raw: String?): String {
        if (raw == null || raw == "null" || raw.length < 2 || !raw.startsWith("\"")) return ""
        val out = StringBuilder()
        var i = 1
        while (i < raw.length - 1) {
            val c = raw[i]
            if (c == '\\' && i + 1 < raw.length - 1) {
                i++
                when (val e = raw[i]) {
                    'n' -> out.append('\n')
                    't' -> out.append('\t')
                    'r' -> out.append('\r')
                    'u' -> if (i + 4 < raw.length) {
                        out.append(raw.substring(i + 1, i + 5).toIntOrNull(16)?.toChar() ?: '?')
                        i += 4
                    }
                    else -> out.append(e)
                }
            } else {
                out.append(c)
            }
            i++
        }
        return out.toString()
    }

    private fun hasAttrId(body: String, id: String): Boolean =
        body.contains("id=$id>") ||
            body.contains("id=$id ") ||
            body.contains("id=\"$id\"") ||
            body.contains("id='$id'")

    /**
     * Recognizes Cloudflare 403/503 responses and POWBlock challenge pages (generic across hosts).
     */
    fun isChallenge(
        code: Int,
        server: String?,
        cfMitigated: String?,
        path: String?,
        contentType: String?,
        bodyPrefix: String?,
    ): Boolean {
        val srv = server.orEmpty()
        if ((code == 403 || code == 503) && (srv.contains("cloudflare", ignoreCase = true) || cfMitigated != null)) {
            return true
        }
        if (code !in listOf(200, 403, 503)) return false
        val body = bodyPrefix.orEmpty().lowercase()
        val isHtml = contentType.isNullOrBlank() || contentType.contains("html", ignoreCase = true)
        if (!isHtml) return false
        if (path.orEmpty().contains("/edge/challenge", ignoreCase = true) && (body.contains("<html") || body.contains("<!doctype html"))) {
            return true
        }
        val html = body.contains("<html") || body.contains("<!doctype html")
        if (!html || !body.contains("<script")) return false
        return body.contains("github.com/8protons/powblock") ||
            (body.contains("challenge-assets/challenge.js") && body.contains("browser verification")) ||
            (body.contains("powblock") && body.contains("browser verification")) ||
            (body.contains("browser verification") && body.contains("not a bot") && hasAttrId(body, "c") && hasAttrId(body, "d"))
    }

    /** The words the app's Browse page turns into its "Site is blocking the app" card. */
    fun error(code: Int) = "Cloudflare protection ($code) — tap WEB to verify"
}

/** Sites whose check just failed: for a short while their other requests fail at once. */
class FailedChecks(private val ttlMs: Long = CheckRules.FAILED_TTL_MS) {
    private val expiresAt = ConcurrentHashMap<String, Long>()

    fun failed(host: String, now: Long, customTtlMs: Long = ttlMs) {
        expiresAt[host] = now + customTtlMs
    }

    fun passed(host: String) {
        expiresAt.remove(host)
    }

    fun recent(host: String, now: Long): Boolean {
        val until = expiresAt[host] ?: return false
        if (now > until) {
            expiresAt.remove(host, until)
            return false
        }
        return true
    }
}
