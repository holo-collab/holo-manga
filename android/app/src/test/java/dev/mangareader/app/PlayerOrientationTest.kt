package dev.mangareader.app

import android.content.pm.ActivityInfo
import org.junit.Assert.assertEquals
import org.junit.Test

class PlayerOrientationTest {
    private fun codes(on: Boolean, dp: Int) = PlayerOrientation.steps(on, dp).map { it.orientation to it.delayed }

    @Test
    fun aPhoneIsTurnedToLandscapeForTheVideo() {
        assertEquals(listOf(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE to false), codes(true, 360))
    }

    @Test
    fun aWideScreenIsLeftAlone() {
        assertEquals(emptyList<Pair<Int, Boolean>>(), codes(true, 720))
    }

    @Test
    fun whenThePlayerClosesAPhoneIsSetBackToPortraitAndThenLeftToTheSensor() {
        // Asking only for "unspecified" leaves a phone lying flat (or on its side) in landscape.
        assertEquals(
            listOf(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT to false, ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED to true),
            codes(false, 360),
        )
    }

    @Test
    fun whenThePlayerClosesAWideScreenIsJustLeftToTheSensor() {
        assertEquals(listOf(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED to false), codes(false, 720))
    }
}
