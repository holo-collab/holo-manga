package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the phone's player hands to the app about the tracks inside a file. */
class FileTracksTest {
    private fun t(kind: Int, id: Long, lang: String, label: String = "", selected: Boolean = false, mime: String = "audio/mp4a-latm", ok: Boolean = true, codecs: String = "") =
        FileTracks.Raw(kind, id, lang, label, selected, mime, ok, codecs)

    @Test
    fun theListGoesToTheAppAsJsonWithWhatIsSelected() {
        val json = FileTracks.json(
            listOf(
                t(FileTracks.AUDIO, 1, "ja", selected = true),
                t(FileTracks.AUDIO, 2, "en"),
                t(FileTracks.SUB, 100, "en", "Full", selected = false, mime = "text/x-ssa"),
            ),
        )
        assertEquals(
            """{"sub":null,"audio":1,"tracks":[{"id":1,"kind":"audio","lang":"ja","label":"","show":true},{"id":2,"kind":"audio","lang":"en","label":"","show":true},{"id":100,"kind":"sub","lang":"en","label":"Full","show":true}]}""",
            json,
        )
    }

    @Test
    fun aSelectedSubtitleIsNamed() {
        val json = FileTracks.json(listOf(t(FileTracks.SUB, 100, "fr", selected = true, mime = "application/x-subrip")))
        assertTrue(json, json.startsWith("""{"sub":100,"audio":null,"""))
        assertTrue(json, json.contains(""""show":true"""))
    }

    @Test
    fun noTracksIsAnEmptyList() {
        assertEquals("""{"sub":null,"audio":null,"tracks":[]}""", FileTracks.json(emptyList()))
    }

    @Test
    fun wordsInTheFilesTitleKeepTheirQuotesAndLineBreaks() {
        val json = FileTracks.json(listOf(t(FileTracks.SUB, 100, "en", "He said \"go\"\nand left \\", mime = "text/vtt")))
        assertTrue(json, json.contains(""""label":"He said \"go\"\nand left \\""""))
    }

    @Test
    fun aPictureSubtitleIsListedButNotShown() {
        // The player turns every subtitle it can read into its own "cues" format and keeps the file's
        // kind in the codecs: the old check looked at the mime alone and never saw a picture.
        val cues = "application/x-media3-cues"
        for (kind in listOf("application/pgs", "application/dvbsubs", "application/vobsub")) {
            val pic = t(FileTracks.SUB, 1, "en", mime = cues, codecs = kind)
            assertTrue("$kind is listed", FileTracks.listable(pic))
            assertFalse("$kind cannot be drawn as text", FileTracks.canShow(pic))
            // Also when the file's kind is all the player says.
            assertFalse(FileTracks.canShow(t(FileTracks.SUB, 1, "en", mime = kind)))
        }
        val json = FileTracks.json(listOf(t(FileTracks.SUB, 1, "en", selected = true, mime = cues, codecs = "application/pgs")))
        assertEquals("""{"sub":null,"audio":null,"tracks":[{"id":1,"kind":"sub","lang":"en","label":"","show":false}]}""", json)
    }

    @Test
    fun textSubtitlesAreShownWhateverTheirFormat() {
        val cues = "application/x-media3-cues"
        for (codec in listOf("application/x-subrip", "text/x-ssa", "text/vtt", "application/x-quicktime-tx3g")) {
            assertTrue(codec, FileTracks.canShow(t(FileTracks.SUB, 1, "en", mime = cues, codecs = codec)))
        }
        assertTrue(FileTracks.canShow(t(FileTracks.SUB, 1, "en", mime = "text/x-ssa")))
    }

    @Test
    fun aSubtitleTheDeviceCannotReadIsListedButNotShownAndAnUnplayableSoundIsLeftOut() {
        val broken = t(FileTracks.SUB, 1, "en", mime = "text/x-unknown", ok = false)
        assertTrue(FileTracks.listable(broken))
        assertFalse(FileTracks.canShow(broken))
        assertFalse("a sound track the phone has no decoder for", FileTracks.listable(t(FileTracks.AUDIO, 1, "en", ok = false)))
        assertTrue(FileTracks.listable(t(FileTracks.AUDIO, 1, "en")))
        val json = FileTracks.json(listOf(t(FileTracks.AUDIO, 2, "en", ok = false)))
        assertEquals("""{"sub":null,"audio":null,"tracks":[]}""", json)
    }

    @Test
    fun anIdIsTheGroupAndTheTrackInIt() {
        assertEquals(0L, FileTracks.id(0, 0))
        assertEquals(103L, FileTracks.id(1, 3))
        assertEquals(1, FileTracks.groupOf(103L))
        assertEquals(3, FileTracks.trackOf(103L))
        assertEquals(12, FileTracks.groupOf(FileTracks.id(12, 7)))
        assertEquals(7, FileTracks.trackOf(FileTracks.id(12, 7)))
    }

    @Test
    fun aCueIsItsLinesJoinedAndNothingWhenEmpty() {
        assertEquals("First test line", FileTracks.cueText(listOf("First test line")))
        assertEquals("One\nTwo", FileTracks.cueText(listOf("One", "Two")))
        assertEquals("", FileTracks.cueText(emptyList()))
        assertEquals("", FileTracks.cueText(listOf(null, "  ")))
        assertEquals("Kept", FileTracks.cueText(listOf(null, "Kept")))
        assertEquals(
            "we're hunters that slaughter our prey.\nmono wo hofuru Jäger",
            FileTracks.cueText(
                listOf(
                    "we're hunters that slaughter our prey.",
                    "45 0 60 b 22.5 76.5 43.5 97.5 60 120 b 81 105",
                    "mono wo hofuru Jäger",
                    "we're hunters that slaughter our prey.",
                    "mono wo hofuru Jäger",
                ),
            ),
        )
        assertEquals("m 12", FileTracks.cueText(listOf("m 12")))
        assertEquals(
            "hiseru garou no jiyuu wo",
            FileTracks.cueText(listOf("hiseru garou no jiyuu wo", "hi", "se", "ru", "rou", "S")),
        )
        assertEquals(
            "Peace of the cattle,\nachiku no annei",
            FileTracks.cueText(listOf("Peace of the cattle,", "achiku no annei", "a", "K")),
        )
    }

    @Test
    fun theKindFromTheAppCommand() {
        assertEquals(FileTracks.SUB, FileTracks.kindOf(0))
        assertEquals(FileTracks.AUDIO, FileTracks.kindOf(1))
        assertNull(FileTracks.idOrNull(-1L))
        assertEquals(5L, FileTracks.idOrNull(5L))
    }
}
