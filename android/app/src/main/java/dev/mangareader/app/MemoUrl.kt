package dev.mangareader.app

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlin.io.encoding.Base64
import kotlin.io.encoding.ExperimentalEncodingApi

/**
 * Newer extensions keep extra details on a title or chapter (its memo) and need them back when it is opened again.
 * The app only stores addresses, so the details ride at the end of the address, in the same form the converted
 * extensions use on desktop and iPhone: a synced library reads the same on every platform.
 */
@OptIn(ExperimentalEncodingApi::class)
object MemoUrl {
    private const val MARK = "#holo_memo="
    private val b64 = Base64.UrlSafe.withPadding(Base64.PaddingOption.ABSENT_OPTIONAL)

    fun encode(url: String, memo: JsonObject?): String {
        if (memo.isNullOrEmpty()) return url
        return url + MARK + b64.encode(memo.toString().encodeToByteArray()).trimEnd('=')
    }

    /** The plain address and the details carried in it (empty when there are none or they can't be read). */
    fun decode(raw: String): Pair<String, JsonObject> {
        val idx = raw.lastIndexOf(MARK)
        if (idx < 0) return raw to JsonObject(emptyMap())
        val memo = runCatching {
            Json.parseToJsonElement(b64.decode(raw.substring(idx + MARK.length)).decodeToString()) as? JsonObject
        }.getOrNull() ?: JsonObject(emptyMap())
        return raw.substring(0, idx) to memo
    }
}
