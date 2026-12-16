package dev.mangareader.app

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

class MemoUrlTest {
    private val memo = JsonObject(mapOf("mangaPath" to JsonPrimitive("/title/secret-class-uncensored/")))

    // The same address the converted extension gives on desktop and iPhone, so a synced library reads on every platform.
    private val desktop = "chapter-1#holo_memo=eyJtYW5nYVBhdGgiOiIvdGl0bGUvc2VjcmV0LWNsYXNzLXVuY2Vuc29yZWQvIn0"

    @Test fun an_item_with_details_carries_them_in_its_address_as_on_desktop() {
        assertEquals(desktop, MemoUrl.encode("chapter-1", memo))
    }

    @Test fun an_item_without_details_keeps_its_plain_address() {
        assertEquals("chapter-1", MemoUrl.encode("chapter-1", JsonObject(emptyMap())))
        assertEquals("chapter-1", MemoUrl.encode("chapter-1", null))
    }

    @Test fun the_details_come_back_out_of_the_address() {
        assertEquals("chapter-1" to memo, MemoUrl.decode(desktop))
    }

    @Test fun a_plain_address_has_no_details() {
        assertEquals("/manga/1#page" to JsonObject(emptyMap()), MemoUrl.decode("/manga/1#page"))
    }

    @Test fun broken_details_are_dropped_and_the_address_kept() {
        assertEquals("chapter-1" to JsonObject(emptyMap()), MemoUrl.decode("chapter-1#holo_memo=***"))
    }
}
