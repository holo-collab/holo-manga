package dev.mangareader.app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayOutputStream

class MkvFontExtractorTest {
    private fun vintSize(n: Int): ByteArray = when {
        n < 127 -> byteArrayOf((0x80 or n).toByte())
        n < 16383 -> byteArrayOf((0x40 or (n ushr 8)).toByte(), (n and 0xFF).toByte())
        else -> byteArrayOf(0x20, ((n ushr 16) and 0xFF).toByte(), ((n ushr 8) and 0xFF).toByte(), (n and 0xFF).toByte())
    }

    private fun elem(idHex: Long, payload: ByteArray): ByteArray {
        val idBytes = ByteArrayOutputStream()
        var shift = 56
        var started = false
        while (shift >= 0) {
            val b = ((idHex ushr shift) and 0xFFL).toInt()
            if (b != 0 || started) {
                idBytes.write(b)
                started = true
            }
            shift -= 8
        }
        val out = ByteArrayOutputStream()
        out.write(idBytes.toByteArray())
        out.write(vintSize(payload.size))
        out.write(payload)
        return out.toByteArray()
    }

    private fun uintBytes(v: Long): ByteArray {
        val out = ByteArrayOutputStream()
        var started = false
        for (shift in 56 downTo 0 step 8) {
            val b = ((v ushr shift) and 0xFFL).toInt()
            if (b != 0 || started || shift == 0) {
                out.write(b)
                started = true
            }
        }
        return out.toByteArray()
    }

    @Test
    fun findsAttachmentsOffsetFromSeekHead() {
        val seekEntry = elem(
            0x4DBBL,
            elem(0x53ABL, uintBytes(0x1941A469L)) + elem(0x53ACL, uintBytes(123456L)),
        )
        val seekHead = elem(0x114D9B74L, seekEntry)
        val ebml = elem(0x1A45DFA3L, byteArrayOf(1, 2))
        val segPayload = seekHead + ByteArray(32)
        val seg = elem(0x18538067L, segPayload)
        val stream = ebml + seg
        // Segment header starts right after `ebml`; 0x18538067 is 4 bytes + 1 byte vintSize = 5 bytes.
        val expectedSegDataOffset = ebml.size + 5L
        assertEquals(expectedSegDataOffset + 123456L, MkvFontExtractor.findAttachmentsOffset(stream))
    }

    @Test
    fun extractsOnlyFontAttachments() {
        val fontBytes = byteArrayOf(0x00, 0x01, 0x00, 0x00, 0x41, 0x42)
        val attachedFont = elem(
            0x61A7L,
            elem(0x466EL, "CustomAnime.ttf".toByteArray()) +
                elem(0x4660L, "application/x-truetype-font".toByteArray()) +
                elem(0x465CL, fontBytes),
        )
        val attachedCover = elem(
            0x61A7L,
            elem(0x466EL, "cover.png".toByteArray()) +
                elem(0x4660L, "image/png".toByteArray()) +
                elem(0x465CL, byteArrayOf(9, 8, 7)),
        )
        val payload = attachedFont + attachedCover
        val got = mutableListOf<Pair<String, ByteArray>>()
        MkvFontExtractor.parseAttachments(payload) { name, data -> got += name to data }
        assertEquals(1, got.size)
        assertEquals("CustomAnime.ttf", got[0].first)
        assertArrayEquals(fontBytes, got[0].second)
    }
}
