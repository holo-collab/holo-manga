package eu.kanade.tachiyomi.network

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import kotlinx.coroutines.suspendCancellableCoroutine
import org.json.JSONArray
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/**
 * Lightweight JS evaluator for Mihon extensions that call `Injekt.get<JavaScriptEngine>()`.
 * Evaluates JS safely via an offscreen Android WebView on the main thread (zero extra native binary).
 */
class JavaScriptEngine(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())

    @Suppress("UNCHECKED_CAST")
    suspend fun <T> evaluate(script: String): T = suspendCancellableCoroutine { cont ->
        main.post {
            try {
                val wv = WebView(context)
                wv.settings.javaScriptEnabled = true
                wv.evaluateJavascript("(function(){ return ($script); })()") { raw ->
                    try {
                        wv.destroy()
                    } catch (_: Throwable) {}
                    if (!cont.isActive) return@evaluateJavascript
                    try {
                        val decoded: Any? = when {
                            raw == null || raw == "null" -> null
                            raw.startsWith("\"") && raw.endsWith("\"") ->
                                JSONArray("[$raw]").getString(0)
                            raw == "true" -> true
                            raw == "false" -> false
                            raw.toIntOrNull() != null -> raw.toInt()
                            raw.toDoubleOrNull() != null -> raw.toDouble()
                            else -> raw
                        }
                        cont.resume(decoded as T)
                    } catch (t: Throwable) {
                        cont.resumeWithException(t)
                    }
                }
            } catch (t: Throwable) {
                if (cont.isActive) cont.resumeWithException(t)
            }
        }
    }
}
