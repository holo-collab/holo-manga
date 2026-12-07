package dev.mangareader.app

import android.media.AudioManager

/**
 * What the player does when the phone's sound focus changes, given the phone's sound mode.
 * Plain: a video call (the phone is in "communication" mode) takes the focus but must not
 * stop the video; a real phone call or a ringing phone still does.
 */
object CallFocusRule {
    enum class Action {
        /** Carry on as before. */
        KEEP_PLAYING,
        /** Stop for good: another app took over. */
        PAUSE,
        /** Stop now, carry on when the focus comes back. */
        PAUSE_UNTIL_BACK,
        /** Keep playing quietly. */
        DUCK,
        /** Full volume again, and carry on if we had stopped only for the interruption. */
        RESTORE,
    }

    fun onFocusChange(change: Int, audioMode: Int): Action = when (change) {
        AudioManager.AUDIOFOCUS_GAIN -> Action.RESTORE
        AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> Action.DUCK
        AudioManager.AUDIOFOCUS_LOSS_TRANSIENT ->
            if (inVideoCall(audioMode)) Action.KEEP_PLAYING else Action.PAUSE_UNTIL_BACK
        AudioManager.AUDIOFOCUS_LOSS ->
            if (inVideoCall(audioMode)) Action.KEEP_PLAYING else Action.PAUSE
        else -> Action.KEEP_PLAYING
    }

    /** A call made by an app (Meet and the like) puts the phone in "communication" mode. A real phone call is another mode. */
    private fun inVideoCall(audioMode: Int) = audioMode == AudioManager.MODE_IN_COMMUNICATION

    /** May the video play after asking for the focus? [granted] is the phone's answer. */
    fun mayPlay(granted: Boolean, audioMode: Int): Boolean = granted || inVideoCall(audioMode)
}
