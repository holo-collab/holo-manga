package dev.mangareader.app

import android.content.pm.ActivityInfo

/** Which screen orientations to ask Android for when the player opens or closes. */
object PlayerOrientation {
    /** A phone (not a tablet or an unfolded Fold) is turned to landscape for the video. */
    const val PHONE_MAX_DP = 600

    /**
     * The requests to make, in order. `delayed` ones are made a moment after the one before, so
     * Android has already turned the screen.
     */
    class Step(val orientation: Int, val delayed: Boolean = false)

    fun steps(playerOn: Boolean, smallestWidthDp: Int): List<Step> {
        val phone = smallestWidthDp < PHONE_MAX_DP
        return when {
            playerOn && phone -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE))
            playerOn -> emptyList()
            // Leaving: a phone is first put back upright (asking only for "unspecified" leaves one that
            // lies flat, or on its side, stuck in landscape), then left to the sensor again.
            phone -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT), Step(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, delayed = true))
            else -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED))
        }
    }
}
