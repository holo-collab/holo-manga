package dev.mangareader.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DirectMediaTest {
    @Test
    fun eligibilityMatchesStandardContainersAndRejectsOthers() {
        assertTrue(DirectMediaRules.isEligible("https://cdn.example.com/ep1.mp4?token=abc#t=1", 0, true, null))
        assertTrue(DirectMediaRules.isEligible("http://192.168.1.5:8080/anime.M3U8", 0, true, null))
        assertTrue(DirectMediaRules.isEligible("/sdcard/Movies/ep1.mov", 0, true, null))
        assertTrue(DirectMediaRules.isEligible("file:///data/user/0/clip.m4v", 0, true, null))
        assertTrue(DirectMediaRules.isEligible("content://media/external/video/clip.webm", 0, true, null))

        assertFalse(DirectMediaRules.isEligible("https://cdn.example.com/ep1.mkv", 0, true, null))
        assertFalse(DirectMediaRules.isEligible("https://cdn.example.com/ep1.mp4", 1, true, null))
        assertFalse(DirectMediaRules.isEligible("https://cdn.example.com/ep1.mp4", 0, false, null))
        assertFalse(DirectMediaRules.isEligible("https://cdn.example.com/ep1.mp4", 0, true, "[Script Info]\nTitle: Test"))
        assertFalse(DirectMediaRules.isEligible("https://cdn.example.com/ep1.mp4", 0, true, null, disabledForDebug = true))
        assertFalse(DirectMediaRules.isEligible("magnet:?xt=urn:btih:abc", 0, true, null))
    }

    @Test
    fun trackFormattingMatchesHoloAndroidVideoIds() {
        val tracks = listOf(
            DirectMediaRules.RawTrack(0, isSub = false, isTimedText = false, lang = "jpn"),
            DirectMediaRules.RawTrack(1, isSub = false, isTimedText = false, lang = "eng"),
            DirectMediaRules.RawTrack(2, isSub = true, isTimedText = true, lang = "eng"),
            DirectMediaRules.RawTrack(3, isSub = true, isTimedText = false, lang = "und"),
        )
        val json = JSONObject(DirectMediaRules.formatTracksJson(tracks, selectedAudioMpIdx = 1, selectedSubMpIdx = 2))
        assertEquals(1001, json.getInt("audio"))
        assertEquals(2000, json.getInt("sub"))
        val arr = json.getJSONArray("tracks")
        assertEquals(4, arr.length())
        assertEquals("Japanese", arr.getJSONObject(0).getString("label"))
        assertEquals(1000, arr.getJSONObject(0).getInt("id"))
        assertEquals("Track 2", arr.getJSONObject(3).getString("label"))
        assertEquals(2001, arr.getJSONObject(3).getInt("id"))
    }

    @Test
    fun parsesSrtAndVttAndComputesExactBoundaries() {
        val srt = """
            1
            00:00:01,500 --> 00:00:04,000
            <i>Hello</i> world!

            2
            00:00:06,000 --> 00:00:08,250
            Second line
        """.trimIndent()
        val cues = DirectMediaRules.parseSubtitles(srt)
        assertEquals(2, cues.size)
        assertEquals("Hello world!", cues[0].text)
        assertEquals(null to 1500L, DirectMediaRules.cueStateAt(cues, 0L))
        assertEquals("Hello world!" to 4000L, DirectMediaRules.cueStateAt(cues, 2000L))
        assertEquals(null to 6000L, DirectMediaRules.cueStateAt(cues, 4500L))
        val endState = DirectMediaRules.cueStateAt(cues, 9000L)
        assertNull(endState.first)
        assertNull(endState.second)

        val vtt = "WEBVTT\n\n00:02.100 --> 00:05.000 align:center\nTest cue\n"
        val vttCues = DirectMediaRules.parseSubtitles(vtt)
        assertEquals(1, vttCues.size)
        assertEquals(2100L, vttCues[0].startMs)
        assertEquals(5000L, vttCues[0].endMs)
        assertEquals("Test cue", vttCues[0].text)
    }

    @Test
    fun cubicGainMatchesHoloPlayerAndLibmpv() {
        assertEquals(0.0f, DirectMediaRules.cubicGain(-0.2f), 1e-6f)
        assertEquals(0.0f, DirectMediaRules.cubicGain(0.0f), 1e-6f)
        assertEquals(0.015625f, DirectMediaRules.cubicGain(0.25f), 1e-6f)
        assertEquals(0.125f, DirectMediaRules.cubicGain(0.5f), 1e-6f)
        assertEquals(1.0f, DirectMediaRules.cubicGain(1.0f), 1e-6f)
        assertEquals(1.0f, DirectMediaRules.cubicGain(1.5f), 1e-6f)
    }
}
