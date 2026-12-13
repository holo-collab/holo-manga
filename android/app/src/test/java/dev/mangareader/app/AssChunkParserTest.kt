package dev.mangareader.app

import androidx.media3.common.C
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class AssChunkParserTest {
    @Test
    fun parsesMatroska11ColKaraokeWithCommasInText() {
        val cols = PlayerHost.DEFAULT_ASS_COLUMNS
        var nextId = 100
        val line = "Dialogue: 0:02:50:15,0:02:54:65,0,2,OP_JP,Singer,0,0,0,karaoke,{\\k25}Guren, no {\\k30}yumiya!"
        val parsed = PlayerHost.parseAssDialogueLines(line, cols) { nextId++ }
        assertEquals(1, parsed.size)
        val item = parsed[0]
        assertEquals(100, item.eventId)
        assertEquals(170_150_000L, item.startUs)
        assertEquals(174_650_000L, item.endUs)
        assertEquals(4_500_000L, item.durUs)
        assertEquals(4_500L, item.durMs)
        assertEquals("100,2,OP_JP,Singer,0,0,0,karaoke,{\\k25}Guren, no {\\k30}yumiya!", item.chunk)
    }

    @Test
    fun preservesVectorDrawingAndTagOnlyLines() {
        val cols = PlayerHost.DEFAULT_ASS_COLUMNS
        var nextId = 7
        val drawing = "Dialogue: 0:00:10.00,0:00:12.50,0,1,Sign,,0,0,0,,{\\p1\\pos(640,360)}m 0 0 l 100 0 100 100 0 100{\\p0}"
        val parsed = PlayerHost.parseAssDialogueLines(drawing, cols) { nextId++ }
        assertEquals(1, parsed.size)
        assertEquals(2_500L, parsed[0].durMs)
        assertEquals(
            "7,1,Sign,,0,0,0,,{\\p1\\pos(640,360)}m 0 0 l 100 0 100 100 0 100{\\p0}",
            parsed[0].chunk,
        )
    }

    @Test
    fun allocatesDistinctMonotonicEventIdsForRepeatedDialogue() {
        val cols = PlayerHost.DEFAULT_ASS_COLUMNS
        var nextId = 1
        val twoIdentical = """
            Dialogue: 0:01:00:00,0:01:02:00,0,0,Default,,0,0,0,,Hey!
            Dialogue: 0:02:00:00,0:02:02:00,0,0,Default,,0,0,0,,Hey!
        """.trimIndent()
        val parsed = PlayerHost.parseAssDialogueLines(twoIdentical, cols) { nextId++ }
        assertEquals(2, parsed.size)
        assertNotEquals(parsed[0].eventId, parsed[1].eventId)
        assertEquals(1, parsed[0].eventId)
        assertEquals(2, parsed[1].eventId)
        assertEquals("1,0,Default,,0,0,0,,Hey!", parsed[0].chunk)
        assertEquals("2,0,Default,,0,0,0,,Hey!", parsed[1].chunk)
    }

    @Test
    fun parsesColonAndDotCentisecondTimecodes() {
        assertEquals(4_200_000L, PlayerHost.parseAssTimeUs("0:00:04:20"))
        assertEquals(4_200_000L, PlayerHost.parseAssTimeUs("0:00:04.20"))
        assertEquals(3_723_050_000L, PlayerHost.parseAssTimeUs("1:02:03.05"))
        assertEquals(C.TIME_UNSET, PlayerHost.parseAssTimeUs("invalid"))
    }
}
