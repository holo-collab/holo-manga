package dev.mangareader.app

import org.junit.Assert.assertArrayEquals
import org.junit.Test

class PlayerGesturesTest {
    @Test
    fun bottomStripAcrossTheWidthCappedAt200dp() {
        // Folded Fold in landscape: 2520 x 1080 px at 2.625 px per dp -> 200 dp = 525 px.
        assertArrayEquals(intArrayOf(0, 555, 2520, 1080), PlayerGestures.backExclusion(2520, 1080, 2.625f))
    }

    @Test
    fun shortScreenReservesAllOfIt() {
        assertArrayEquals(intArrayOf(0, 0, 800, 400), PlayerGestures.backExclusion(800, 400, 3f))
    }
}
