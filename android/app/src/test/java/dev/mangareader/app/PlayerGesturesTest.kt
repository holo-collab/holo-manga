package dev.mangareader.app

import org.junit.Assert.assertArrayEquals
import org.junit.Test

class PlayerGesturesTest {
    @Test
    fun theSystemsOwnWidthsAreKept() {
        assertArrayEquals(intArrayOf(63, 63), PlayerGestures.edgeStrips(63, 63, 1080))
    }

    @Test
    fun noGestureNavigationMeansNoStrip() {
        assertArrayEquals(intArrayOf(0, 0), PlayerGestures.edgeStrips(0, 0, 1080))
    }

    @Test
    fun anOddReadingNeverEatsMoreThanAThirdOfTheScreen() {
        assertArrayEquals(intArrayOf(0, 360), PlayerGestures.edgeStrips(-5, 900, 1080))
    }
}
