package eu.kanade.tachiyomi.network

import android.content.Context
import app.cash.quickjs.QuickJs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Runs JavaScript for extensions that call `Injekt.get<JavaScriptEngine>()`. As in Mihon,
 * each script gets a fresh QuickJS engine (the desktop app's).
 */
class JavaScriptEngine(@Suppress("UNUSED_PARAMETER") context: Context) {
    @Suppress("UNCHECKED_CAST")
    suspend fun <T> evaluate(script: String): T = withContext(Dispatchers.IO) {
        QuickJs.create().use { it.evaluate(script) as T }
    }
}
