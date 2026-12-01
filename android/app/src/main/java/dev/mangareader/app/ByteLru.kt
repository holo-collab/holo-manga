package dev.mangareader.app

/** A thread-safe memory cache of byte arrays that drops the least recently used ones past [capBytes]. */
class ByteLru(private val capBytes: Long) {
    private val map = LinkedHashMap<String, ByteArray>(64, 0.75f, true)
    private var bytes = 0L

    @Synchronized
    fun get(key: String): ByteArray? = map[key]

    @Synchronized
    fun put(key: String, value: ByteArray) {
        map.remove(key)?.let { bytes -= it.size }
        if (value.size > capBytes) return
        map[key] = value
        bytes += value.size
        val it = map.entries.iterator()
        while (bytes > capBytes && it.hasNext()) {
            bytes -= it.next().value.size
            it.remove()
        }
    }

    @Synchronized
    fun size(): Long = bytes
}
