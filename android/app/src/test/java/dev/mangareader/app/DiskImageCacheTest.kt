package dev.mangareader.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class DiskImageCacheTest {
    @Test
    fun `names match fnv1a layout and avoid collisions`() {
        val u1 = DiskImageCache.coverUrlName("https://cdn.example/a.jpg")
        val u2 = DiskImageCache.coverUrlName("https://cdn.example/b.jpg")
        val k1 = DiskImageCache.coverKeyName("cov:42:/manga/one")
        val p1 = DiskImageCache.pageCacheName(42L, "https://cdn.example/p1.webp")
        val p2 = DiskImageCache.pageCacheName(43L, "https://cdn.example/p1.webp")

        assertTrue(u1.startsWith("u_"))
        assertTrue(k1.startsWith("k_"))
        assertTrue(p1.startsWith("p_"))
        assertEquals(18, u1.length)
        assertNotEquals(u1, u2)
        assertNotEquals(p1, p2)
    }

    @Test
    fun `writeAtomic and trimLru keep newest entries under cap`() {
        val dir = Files.createTempDirectory("holo-page-lru-").toFile()
        try {
            val oldFile = File(dir, "oldest")
            val midFile = File(dir, "middle")
            val newFile = File(dir, "newest")
            val payload = ByteArray(100) { 7 }

            assertTrue(DiskImageCache.writeAtomic(oldFile, payload))
            assertTrue(DiskImageCache.writeAtomic(midFile, payload))
            assertTrue(DiskImageCache.writeAtomic(newFile, payload))

            assertTrue(oldFile.setLastModified(1_000_000L))
            assertTrue(midFile.setLastModified(2_000_000L))
            assertTrue(newFile.setLastModified(3_000_000L))

            assertArrayEquals(payload, DiskImageCache.readHit(newFile))

            DiskImageCache.trimLru(dir, maxBytes = 250L, targetBytes = 150L)

            assertFalse(oldFile.exists())
            assertFalse(midFile.exists())
            assertTrue(newFile.exists())
            assertNull(DiskImageCache.readHit(oldFile))
        } finally {
            dir.deleteRecursively()
        }
    }
}
