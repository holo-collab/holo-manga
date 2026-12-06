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

    /**
     * The rotate button's choice: sideways in either direction (following how the phone is held), or
     * upright. Applies at once, and holds until the player closes.
     */
    fun lockStep(upright: Boolean): Step =
        Step(if (upright) ActivityInfo.SCREEN_ORIENTATION_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE)

    /**
     * `autoRotate` is the phone's auto-rotate setting, `heldSideways` how the phone is held right now.
     * Closing a player on a phone that auto-rotates and is held sideways must not go through
     * portrait: the sensor would turn it straight back, and the screen would turn twice.
     */
    fun steps(playerOn: Boolean, smallestWidthDp: Int, autoRotate: Boolean = false, heldSideways: Boolean = false): List<Step> {
        val phone = smallestWidthDp < PHONE_MAX_DP
        return when {
            playerOn && phone -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE))
            playerOn -> emptyList()
            // Leaving: a phone is first put back upright (asking only for "unspecified" leaves one that
            // lies flat, or on its side, stuck in landscape), then left to the sensor again.
            phone && autoRotate && heldSideways -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED))
            phone -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT), Step(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, delayed = true))
            else -> listOf(Step(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED))
        }
    }
}
