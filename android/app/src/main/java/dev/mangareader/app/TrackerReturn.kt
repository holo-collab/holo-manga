package dev.mangareader.app

/**
 * The address a list site sends the browser back to after a sign-in. Android may have closed
 * the app while the browser was open, so the address can arrive in the first moment of a fresh
 * start, before the engine runs: the newest one waits here and is handed over once.
 */
object TrackerReturn {
    /** The hosts of the fixed return addresses, such as `holomanga://anilist-auth`. */
    private val HOSTS = setOf("anilist-auth", "myanimelist-auth", "shikimori-auth", "bangumi-auth", "hikka-auth", "mangabaka-auth")
    private const val SCHEME = "holomanga://"

    /**
     * Comick's address is the app's own reverse-domain scheme with a path and no host:
     * `dev.mangareader.app:/comick-auth`, one slash, exactly as the site is given it.
     */
    private const val COMICK = "dev.mangareader.app:/comick-auth"
    private const val COMICK_TWO_SLASHES = "dev.mangareader.app://comick-auth"

    private val lock = Any()
    private var waiting: String? = null
    private var deliver: ((String) -> Unit)? = null

    private fun hostOf(uri: String): String =
        uri.removePrefix(SCHEME).substringBefore('/').substringBefore('?').substringBefore('#')

    private fun cut(rest: String): String = rest.substringBefore('?').substringBefore('#').trimEnd('/')

    /** The address in the form the engine matches, or null when it is no sign-in return. */
    private fun canonical(uri: String): String? = when {
        uri.startsWith(SCHEME) -> if (hostOf(uri) in HOSTS) uri else null
        uri.startsWith(COMICK) -> if (cut(uri.removePrefix("dev.mangareader.app:/")) == "comick-auth") uri else null
        // Tolerated: a browser that writes the empty authority out.
        uri.startsWith(COMICK_TWO_SLASHES) -> if (cut(uri.removePrefix("dev.mangareader.app://")) == "comick-auth") COMICK + uri.removePrefix(COMICK_TWO_SLASHES) else null
        else -> null
    }

    fun isReturn(uri: String): Boolean = canonical(uri) != null

    /** A link came in. It goes to the engine now if the engine is ready, else the newest waits. */
    fun receive(raw: String) {
        val uri = canonical(raw) ?: return
        val to = synchronized(lock) {
            val d = deliver
            if (d == null) waiting = uri
            d
        }
        to?.invoke(uri)
    }

    /** The engine can take addresses now: the one that waited (if any) is handed over, once. */
    fun engineReady(deliver: (String) -> Unit) {
        val kept = synchronized(lock) {
            this.deliver = deliver
            waiting.also { waiting = null }
        }
        kept?.let(deliver)
    }

    /** Scheme and host (or path) only: the rest holds the sign-in's secrets. */
    fun forLog(uri: String): String = when {
        canonical(uri) == null -> "(an address)"
        uri.startsWith(SCHEME) -> SCHEME + hostOf(uri)
        else -> COMICK
    }

    internal fun resetForTest() = synchronized(lock) {
        waiting = null
        deliver = null
    }
}
