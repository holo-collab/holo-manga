@file:OptIn(InternalCoroutinesApi::class)

package holo

import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.MainCoroutineDispatcher
import kotlinx.coroutines.internal.MainDispatcherFactory
import kotlin.coroutines.CoroutineContext

/**
 * Dispatchers.Main for extensions: on a phone it is the app's main thread, here it is
 * the helper's stand-in one (android.os.Looper), so code that switches to it behaves
 * the same. Found by kotlinx-coroutines through META-INF/services.
 */
private class LooperDispatcher(private val immediateOnMain: Boolean) : MainCoroutineDispatcher() {
    private val handler = Handler(Looper.getMainLooper())

    override val immediate: MainCoroutineDispatcher by lazy { if (immediateOnMain) this else LooperDispatcher(true) }

    override fun isDispatchNeeded(context: CoroutineContext): Boolean = !immediateOnMain || Looper.myLooper() == null

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        handler.post(block)
    }

    override fun toString(): String = if (immediateOnMain) "Dispatchers.Main.immediate" else "Dispatchers.Main"
}

class HelperMainDispatcherFactory : MainDispatcherFactory {
    override val loadPriority: Int get() = Int.MAX_VALUE / 2

    override fun createDispatcher(allFactories: List<MainDispatcherFactory>): MainCoroutineDispatcher = LooperDispatcher(false)
}
