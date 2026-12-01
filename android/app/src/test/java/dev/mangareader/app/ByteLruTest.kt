package dev.mangareader.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ByteLruTest {
    @Test
    fun keepsWhatFitsAndDropsTheLeastRecentlyUsed() {
        val c = ByteLru(10)
        c.put("a", ByteArray(4) { 1 })
        c.put("b", ByteArray(4) { 2 })
        assertArrayEquals(ByteArray(4) { 1 }, c.get("a")) // "a" is now the most recent
        c.put("c", ByteArray(4) { 3 })
        assertNull("b was used least recently", c.get("b"))
        assertEquals(8, c.size())
    }

    @Test
    fun anItemBiggerThanTheWholeCacheIsNotKept() {
        val c = ByteLru(10)
        c.put("a", ByteArray(4))
        c.put("big", ByteArray(11))
        assertNull(c.get("big"))
        assertEquals(4, c.size())
    }

    @Test
    fun replacingAnItemCountsItsNewSize() {
        val c = ByteLru(10)
        c.put("a", ByteArray(4))
        c.put("a", ByteArray(6))
        assertEquals(6, c.size())
    }
}
