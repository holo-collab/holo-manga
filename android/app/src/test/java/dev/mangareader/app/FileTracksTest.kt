package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the phone's player hands to the app about the tracks inside a file. */
class FileTracksTest {
    private fun t(kind: Int, id: Long, lang: String, label: String = "", selected: Boolean = false, mime: String = "audio/mp4a-latm", ok: Boolean = true) =
        FileTracks.Raw(kind, id, lang, label, selected, mime, ok)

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
            """{"sub":null,"audio":1,"tracks":[{"id":1,"kind":"audio","lang":"ja","label":""},{"id":2,"kind":"audio","lang":"en","label":""},{"id":100,"kind":"sub","lang":"en","label":"Full"}]}""",
            json,
        )
    }

    @Test
    fun aSelectedSubtitleIsNamed() {
        val json = FileTracks.json(listOf(t(FileTracks.SUB, 100, "fr", selected = true, mime = "application/x-subrip")))
        assertTrue(json, json.startsWith("""{"sub":100,"audio":null,"""))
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
    fun picturesThePhoneCannotDrawAndTracksItCannotPlayAreNotListed() {
        assertTrue(FileTracks.listable(t(FileTracks.SUB, 1, "en", mime = "text/x-ssa")))
        assertTrue(FileTracks.listable(t(FileTracks.SUB, 1, "en", mime = "application/x-subrip")))
        assertTrue(FileTracks.listable(t(FileTracks.SUB, 1, "en", mime = "text/vtt")))
        assertFalse("a picture subtitle (PGS) cannot be drawn as text", FileTracks.listable(t(FileTracks.SUB, 1, "en", mime = "application/pgs")))
        assertFalse(FileTracks.listable(t(FileTracks.SUB, 1, "en", mime = "application/dvbsubs")))
        assertFalse(FileTracks.listable(t(FileTracks.SUB, 1, "en", mime = "application/vobsub")))
        assertFalse("a sound track the phone has no decoder for", FileTracks.listable(t(FileTracks.AUDIO, 1, "en", ok = false)))
        assertTrue(FileTracks.listable(t(FileTracks.AUDIO, 1, "en")))
        val json = FileTracks.json(listOf(t(FileTracks.SUB, 1, "en", mime = "application/pgs"), t(FileTracks.AUDIO, 2, "en", ok = false)))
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
    }

    @Test
    fun theKindFromTheAppCommand() {
        assertEquals(FileTracks.SUB, FileTracks.kindOf(0))
        assertEquals(FileTracks.AUDIO, FileTracks.kindOf(1))
        assertNull(FileTracks.idOrNull(-1L))
        assertEquals(5L, FileTracks.idOrNull(5L))
    }
}
