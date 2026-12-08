package dev.mangareader.app

/**
 * The address a list site sends the browser back to after a sign-in. Android may have closed
 * the app while the browser was open, so the address can arrive in the first moment of a fresh
 * start, before the engine runs: the newest one waits here and is handed over once.
 */
object TrackerReturn {
    /** The hosts of the fixed return addresses, such as `holomanga://anilist-auth`. */
    private val HOSTS = setOf("anilist-auth", "myanimelist-auth", "shikimori-auth", "bangumi-auth")
    private const val SCHEME = "holomanga://"

    private val lock = Any()
    private var waiting: String? = null
    private var deliver: ((String) -> Unit)? = null

    private fun hostOf(uri: String): String =
        uri.removePrefix(SCHEME).substringBefore('/').substringBefore('?').substringBefore('#')

    fun isReturn(uri: String): Boolean = uri.startsWith(SCHEME) && hostOf(uri) in HOSTS

    /** A link came in. It goes to the engine now if the engine is ready, else the newest waits. */
    fun receive(uri: String) {
        if (!isReturn(uri)) return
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

    /** Scheme and host only: the rest holds the sign-in's secrets. */
    fun forLog(uri: String): String = if (isReturn(uri)) SCHEME + hostOf(uri) else "(an address)"

    internal fun resetForTest() = synchronized(lock) {
        waiting = null
        deliver = null
    }
}
