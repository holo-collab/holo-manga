package dev.mangareader.app

import android.content.pm.ActivityInfo
import org.junit.Assert.assertEquals
import org.junit.Test

class PlayerOrientationTest {
    private fun codes(on: Boolean, dp: Int, auto: Boolean = false, sideways: Boolean = false) =
        PlayerOrientation.steps(on, dp, autoRotate = auto, heldSideways = sideways).map { it.orientation to it.delayed }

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

    @Test
    fun theRotateButtonLocksSidewaysToEitherDirectionAndUprightToPortrait() {
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, PlayerOrientation.lockStep(upright = false).orientation)
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, PlayerOrientation.lockStep(upright = true).orientation)
        assertEquals(false, PlayerOrientation.lockStep(upright = true).delayed)
    }

    @Test
    fun closingWhileHeldSidewaysWithAutoRotateOnAsksForTheSensorOnlyAndSoTurnsOnceAtMost() {
        // Portrait first and the sensor after it turned the screen twice: up, then sideways again.
        assertEquals(listOf(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED to false), codes(false, 360, auto = true, sideways = true))
    }

    @Test
    fun closingWithAutoRotateOffOrHeldUprightStillGoesThroughPortrait() {
        val both = listOf(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT to false, ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED to true)
        assertEquals(both, codes(false, 360, auto = false, sideways = true))
        assertEquals(both, codes(false, 360, auto = true, sideways = false))
    }

    @Test
    fun aWideScreenClosesTheSameWhateverTheSensorSays() {
        assertEquals(listOf(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED to false), codes(false, 720, auto = true, sideways = true))
    }
}
