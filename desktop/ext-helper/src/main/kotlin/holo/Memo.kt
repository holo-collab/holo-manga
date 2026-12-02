package holo

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import mihon.core.common.extensions.EMPTY
import org.json.JSONObject

/*
 * Some extensions keep extra data (a "memo") with each title and chapter they list, and
 * need it back when asked about that title or chapter. It goes to the app with the
 * listing and comes back with the request, as Mihon keeps it in its library.
 */

/** [memo] as it goes to the app; null when there is none. */
internal fun memoJson(memo: JsonObject): JSONObject? = if (memo.isEmpty()) null else JSONObject(memo.toString())

/** The memo the app sent back with request [m], or an empty one. */
internal fun memoFrom(m: JSONObject): JsonObject =
    m.optJSONObject("memo")?.let { Json.parseToJsonElement(it.toString()).jsonObject } ?: JsonObject.EMPTY
