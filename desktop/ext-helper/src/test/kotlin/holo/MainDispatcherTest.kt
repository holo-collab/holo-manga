package holo

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlin.test.Test
import kotlin.test.assertEquals

class MainDispatcherTest {
    @Test
    fun `work sent to the main dispatcher runs on the helper's main thread`() {
        val thread = runBlocking { withContext(Dispatchers.Main) { Thread.currentThread() } }
        assertEquals(android.os.Looper.getMainLooper().thread, thread)
    }

    @Test
    fun `the immediate main dispatcher runs at once when already on the main thread`() {
        val order = runBlocking {
            withContext(Dispatchers.Main) {
                val seen = mutableListOf<String>()
                withContext(Dispatchers.Main.immediate) { seen += "inner" }
                seen += "after"
                seen
            }
        }
        assertEquals(listOf("inner", "after"), order)
    }
}
