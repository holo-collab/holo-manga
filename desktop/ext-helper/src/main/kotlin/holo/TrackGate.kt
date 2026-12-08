package holo

import dev.mangareader.app.TrackerGateCore
import okhttp3.OkHttpClient
import org.json.JSONObject

/**
 * Sends a self-hosted server's tracker request with the loaded source's own client. Answers the
 * same JSON the phone's `TrackerGate` does: `{status, retry_after, body}` or `{error}`.
 */
internal fun trackRequest(client: OkHttpClient?, m: JSONObject): String = TrackerGateCore.answer(
    client, m.getString("method"), m.getString("url"), m.optString("headers", "{}"),
    if (m.isNull("body") || !m.has("body")) null else m.getString("body"),
)

/** One of the source's saved settings as `{value}`, null when it has none. */
internal fun trackSetting(read: ((String) -> String?)?, m: JSONObject): JSONObject =
    JSONObject().put("value", TrackerGateCore.setting(read, m.getString("key")) ?: JSONObject.NULL)
