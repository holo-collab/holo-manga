package dev.mangareader.app

/**
 * Buffers website deep links (`holomanga://add-repo`, `holomanga://add-extension`, plus
 * `tachiyomi://` and `aniyomi://` on sideload builds) that arrive during cold launch before
 * the Rust engine is ready, and forwards warm links immediately.
 */
object DeepLink {
    private val ACTIONS = setOf("add-repo", "add-extension")
    private val lock = Any()
    private var waiting: String? = null
    private var deliver: ((String) -> Unit)? = null

    fun isDeepLink(raw: String): Boolean {
        val trimmed = raw.trim()
        val sep = trimmed.indexOf("://")
        if (sep <= 0) return false
        val scheme = trimmed.substring(0, sep).lowercase()
        if (scheme !in DeepLinkSchemes.ALLOWED) return false
        val rest = trimmed.substring(sep + 3)
        val host = rest
            .substringBefore('?')
            .substringBefore('#')
            .trimEnd('/')
            .lowercase()
        return host in ACTIONS
    }

    fun receive(raw: String) {
        if (!isDeepLink(raw)) return
        val trimmed = raw.trim()
        val to = synchronized(lock) {
            val d = deliver
            if (d == null) waiting = trimmed
            d
        }
        to?.invoke(trimmed)
    }

    fun engineReady(deliver: (String) -> Unit) {
        val kept = synchronized(lock) {
            this.deliver = deliver
            waiting.also { waiting = null }
        }
        kept?.let(deliver)
    }

    internal fun resetForTest() = synchronized(lock) {
        waiting = null
        deliver = null
    }
}
