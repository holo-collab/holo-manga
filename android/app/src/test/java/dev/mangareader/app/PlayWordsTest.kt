package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The player's failure card says one plain sentence; the technical name stays in the log. */
class PlayWordsTest {
    private val names = listOf(
        "ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED", "ERROR_CODE_PARSING_MANIFEST_MALFORMED", "ERROR_CODE_IO_BAD_HTTP_STATUS",
        "ERROR_CODE_IO_NETWORK_CONNECTION_FAILED", "ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT", "ERROR_CODE_IO_FILE_NOT_FOUND",
        "ERROR_CODE_DECODING_FAILED", "ERROR_CODE_DECODER_INIT_FAILED", "ERROR_CODE_AUDIO_TRACK_INIT_FAILED", "ERROR_CODE_UNSPECIFIED",
        "ERROR_CODE_SOMETHING_NEW", "",
    )

    @Test
    fun no_sentence_carries_an_internal_name_or_the_old_hint() {
        for (n in names) {
            val s = PlayWords.forError(n)
            assertTrue(n + ": " + s, s.isNotBlank() && s.endsWith("."))
            assertFalse(n + ": " + s, s.contains("ERROR", true) || s.contains("_") || s.contains("parsing", true) || s.contains("container", true) || s.contains("try another server", true))
        }
    }

    @Test
    fun each_kind_of_failure_says_what_happened() {
        assertEquals("This site sent something that is not a video this phone can read.", PlayWords.forError("ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED"))
        assertEquals("The site did not answer.", PlayWords.forError("ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT"))
        assertEquals("The site would not hand over this video.", PlayWords.forError("ERROR_CODE_IO_BAD_HTTP_STATUS"))
        assertEquals("This video's format can't be played on this phone.", PlayWords.forError("ERROR_CODE_DECODING_FORMAT_UNSUPPORTED"))
    }

    @Test
    fun a_web_page_in_place_of_a_video_has_its_own_sentence() {
        assertEquals("This site sent a web page instead of a video.", PlayWords.WEB_PAGE)
    }
}
