package dev.mangareader.app

import android.media.AudioManager
import dev.mangareader.app.CallFocusRule.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CallFocusRuleTest {
    private val normal = AudioManager.MODE_NORMAL
    private val videoCall = AudioManager.MODE_IN_COMMUNICATION
    private val phoneCall = AudioManager.MODE_IN_CALL
    private val ringing = AudioManager.MODE_RINGTONE

    private fun change(c: Int, mode: Int) = CallFocusRule.onFocusChange(c, mode)

    @Test fun aVideoCallTakingTheFocusForGoodDoesNotStopTheVideo() =
        assertEquals(Action.KEEP_PLAYING, change(AudioManager.AUDIOFOCUS_LOSS, videoCall))

    @Test fun aVideoCallTakingTheFocusForAWhileDoesNotStopTheVideo() =
        assertEquals(Action.KEEP_PLAYING, change(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, videoCall))

    @Test fun anotherAppStartingForGoodStopsTheVideo() =
        assertEquals(Action.PAUSE, change(AudioManager.AUDIOFOCUS_LOSS, normal))

    @Test fun aShortInterruptionStopsTheVideoUntilTheFocusIsBack() =
        assertEquals(Action.PAUSE_UNTIL_BACK, change(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, normal))

    @Test fun aRealPhoneCallStopsTheVideoUntilItEnds() {
        assertEquals(Action.PAUSE_UNTIL_BACK, change(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, phoneCall))
        assertEquals(Action.PAUSE, change(AudioManager.AUDIOFOCUS_LOSS, phoneCall))
    }

    @Test fun aRingingPhoneStopsTheVideo() {
        assertEquals(Action.PAUSE_UNTIL_BACK, change(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, ringing))
        assertEquals(Action.PAUSE, change(AudioManager.AUDIOFOCUS_LOSS, ringing))
    }

    @Test fun aQuietRequestLowersTheVolumeInEveryMode() {
        for (m in listOf(normal, videoCall, phoneCall, ringing)) {
            assertEquals(Action.DUCK, change(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK, m))
        }
    }

    @Test fun gettingTheFocusBackRestoresInEveryMode() {
        for (m in listOf(normal, videoCall, phoneCall, ringing)) {
            assertEquals(Action.RESTORE, change(AudioManager.AUDIOFOCUS_GAIN, m))
        }
    }

    @Test fun pressingPlayDuringAVideoCallWorksEvenIfThePhoneRefusesTheFocus() =
        assertTrue(CallFocusRule.mayPlay(granted = false, audioMode = videoCall))

    @Test fun aRefusedFocusStillKeepsTheVideoStoppedOutsideAVideoCall() {
        assertFalse(CallFocusRule.mayPlay(granted = false, audioMode = normal))
        assertFalse(CallFocusRule.mayPlay(granted = false, audioMode = phoneCall))
        assertFalse(CallFocusRule.mayPlay(granted = false, audioMode = ringing))
    }

    @Test fun aGrantedFocusAlwaysPlays() {
        for (m in listOf(normal, videoCall, phoneCall, ringing)) assertTrue(CallFocusRule.mayPlay(true, m))
    }
}
