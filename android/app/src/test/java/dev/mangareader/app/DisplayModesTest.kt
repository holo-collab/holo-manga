package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Test

class DisplayModesTest {
    private fun m(id: Int, w: Int, h: Int, hz: Float) = ScreenMode(id, w, h, hz)

    @Test
    fun aScreenWithOnlySixtyStaysOnIt() {
        val only = m(1, 1080, 2520, 60f)
        assertEquals(1, DisplayModes.fastest(only, listOf(only)).id)
    }

    @Test
    fun sixtyAndOneTwentyPicksOneTwenty() {
        val a = m(1, 1080, 2400, 60f)
        val b = m(2, 1080, 2400, 120f)
        assertEquals(2, DisplayModes.fastest(a, listOf(a, b)).id)
        assertEquals(2, DisplayModes.fastest(b, listOf(a, b)).id)
    }

    @Test
    fun otherSizesAreNeverPicked() {
        val cur = m(1, 1080, 2400, 60f)
        val all = listOf(cur, m(2, 1440, 3200, 120f), m(3, 1080, 2400, 90f), m(4, 720, 1600, 120f))
        assertEquals(3, DisplayModes.fastest(cur, all).id)
    }

    @Test
    fun anAdaptiveListWithSeveralSizesPicksTheTopRateAtTheCurrentSize() {
        val all = listOf(
            m(1, 1080, 2340, 1f), m(2, 1080, 2340, 60f), m(3, 1080, 2340, 120f),
            m(4, 1440, 3120, 60f), m(5, 1440, 3120, 120f),
        )
        assertEquals(5, DisplayModes.fastest(all[3], all).id)
        assertEquals(3, DisplayModes.fastest(all[0], all).id)
    }

    @Test
    fun foldedAndUnfoldedScreensUseTheirOwnLists() {
        val cover = listOf(m(1, 1080, 2520, 60f), m(2, 1080, 2520, 120f))
        val inner = listOf(m(10, 2076, 2152, 1f), m(11, 2076, 2152, 120f), m(12, 2076, 2152, 60f))
        assertEquals(2, DisplayModes.fastest(cover[0], cover).id)
        assertEquals(11, DisplayModes.fastest(inner[2], inner).id)
    }

    @Test
    fun theModeRunningNowWinsATie() {
        val a = m(1, 1080, 2400, 120f)
        val b = m(2, 1080, 2400, 120f)
        assertEquals(2, DisplayModes.fastest(b, listOf(a, b)).id)
        // 119.99 against 120 is the same rate: no switch.
        val c = m(3, 1080, 2400, 119.99f)
        assertEquals(3, DisplayModes.fastest(c, listOf(a, c)).id)
    }
}
