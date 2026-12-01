package dev.mangareader.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When ExoPlayer can't decode a video's AV1 track it quietly plays sound only; the software decoder takes over then. */
class Av1FallbackRuleTest {
    @Test
    fun av1_video_the_phone_cannot_decode_switches() {
        assertTrue(PlayerHost.needsAv1Fallback(listOf("video/av01" to false)))
    }

    @Test
    fun av1_the_phone_decodes_stays_on_exoplayer() {
        assertFalse(PlayerHost.needsAv1Fallback(listOf("video/av01" to true)))
    }

    @Test
    fun another_playable_video_track_stays_on_exoplayer() {
        assertFalse(PlayerHost.needsAv1Fallback(listOf("video/av01" to false, "video/avc" to true)))
    }

    @Test
    fun h264_that_fails_is_not_an_av1_problem() {
        assertFalse(PlayerHost.needsAv1Fallback(listOf("video/avc" to false)))
        assertFalse(PlayerHost.needsAv1Fallback(emptyList()))
    }
}
