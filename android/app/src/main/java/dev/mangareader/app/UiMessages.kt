package dev.mangareader.app

import android.content.Context
import org.json.JSONObject

/** The same reviewed catalog is used by the activity and background services. */
internal object UiMessages {
    @Volatile private var current: JSONObject? = null

    // An automatic update can run in a fresh process before the activity starts.
    @Synchronized fun restore(context: Context) {
        if (current != null) return
        val json = context.getSharedPreferences("ui_language", Context.MODE_PRIVATE)
            .getString("messages", null) ?: return
        current = runCatching { JSONObject(json) }.getOrNull()
    }

    fun load(json: String) {
        current = JSONObject(json)
    }

    @Synchronized fun update(context: Context, json: String) {
        load(json)
        context.getSharedPreferences("ui_language", Context.MODE_PRIVATE)
            .edit().putString("messages", json).apply()
    }

    fun text(key: String) = current?.optString(key, key) ?: key
}

internal fun uiText(english: String) = UiMessages.text(english)
