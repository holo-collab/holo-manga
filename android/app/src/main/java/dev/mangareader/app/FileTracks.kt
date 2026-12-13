package dev.mangareader.app

/**
 * The subtitle and sound tracks inside a playing file, in the shape the app's Rust side reads
 * (`AppState::on_file_tracks_json`), and the small rules the phone's player follows to list them.
 * Plain functions, so they are tested without a player.
 */
object FileTracks {
    const val SUB = 0
    const val AUDIO = 1

    /** One track as ExoPlayer lists it. [id] is [id] of its group and its place in the group. */
    data class Raw(
        val kind: Int,
        val id: Long,
        val lang: String,
        val label: String,
        val selected: Boolean,
        val mime: String,
        /** The phone can play or decode it. */
        val supported: Boolean,
        /**
         * What the file says the track is, when [mime] is the player's own "cues" format (the player
         * turns each subtitle it can read into that and keeps the file's kind here).
         */
        val codecs: String = "",
    )

    /**
     * A sound track the phone cannot play is left out. A subtitle track is always listed, so the
     * person sees it is there; [canShow] says whether it can be drawn.
     */
    fun listable(t: Raw): Boolean = t.kind == SUB || t.supported

    /** The app draws text only: a picture subtitle (PGS, VobSub, DVB) or a track the phone cannot read is not shown. */
    fun canShow(t: Raw): Boolean = when (t.kind) {
        SUB -> t.supported && t.mime !in PICTURE_SUBTITLES && t.codecs !in PICTURE_SUBTITLES
        else -> t.supported
    }

    private val PICTURE_SUBTITLES = setOf("application/pgs", "application/dvbsubs", "application/vobsub")

    /** A track's number: its group, and its place in it (a group holds fewer than 100). */
    fun id(group: Int, track: Int): Long = group * 100L + track

    fun groupOf(id: Long): Int = (id / 100).toInt()

    fun trackOf(id: Long): Int = (id % 100).toInt()

    fun kindOf(fromApp: Int): Int = if (fromApp == 0) SUB else AUDIO

    /** The app sends -1 for "none". */
    fun idOrNull(fromApp: Long): Long? = fromApp.takeIf { it >= 0 }

    /** `{"sub":id|null,"audio":id|null,"tracks":[{"id":..,"kind":"sub"|"audio","lang":"..","label":"..","show":true|false}]}` */
    fun json(all: List<Raw>): String {
        val tracks = all.filter(::listable)
        val sub = tracks.firstOrNull { it.kind == SUB && it.selected && canShow(it) }?.id
        val audio = tracks.firstOrNull { it.kind == AUDIO && it.selected }?.id
        val list = tracks.joinToString(",") {
            """{"id":${it.id},"kind":"${if (it.kind == SUB) "sub" else "audio"}","lang":${quote(it.lang)},"label":${quote(it.label)},"show":${canShow(it)}}"""
        }
        return """{"sub":${sub ?: "null"},"audio":${audio ?: "null"},"tracks":[$list]}"""
    }

    private fun quote(s: String): String {
        val sb = StringBuilder("\"")
        for (c in s) {
            when {
                c == '"' -> sb.append("\\\"")
                c == '\\' -> sb.append("\\\\")
                c == '\n' -> sb.append("\\n")
                c == '\r' -> sb.append("\\r")
                c == '\t' -> sb.append("\\t")
                c < ' ' -> sb.append(String.format("\\u%04x", c.code))
                else -> sb.append(c)
            }
        }
        return sb.append('"').toString()
    }

    private val assDrawingToken = Regex("""^(?:[mnlbspc]|-?\d+(?:\.\d+)?)$""")

    private fun isAssDrawingLine(line: String): Boolean {
        val tokens = line.trim().split(Regex("""\s+"""))
        if (tokens.size < 3) return false
        var hasCmd = false
        var nums = 0
        for (tok in tokens) {
            if (!assDrawingToken.matches(tok)) return false
            if (tok.length == 1 && tok[0] in "mnlbspc") hasCmd = true else nums++
        }
        return hasCmd && nums >= 2
    }

    /** The words of the cue on screen: its texts one under the other, empty when there is none. */
    fun cueText(texts: List<CharSequence?>): String {
        val lines = texts
            .asSequence()
            .filterNotNull()
            .flatMap { it.toString().lineSequence() }
            .map { it.trim() }
            .filter { it.isNotEmpty() && !isAssDrawingLine(it) }
            .distinct()
            .toList()
        // ASS karaoke templates emit one Cue per syllable/letter (`hi`, `se`, `ru`, `K`, `a`, ...).
        // Drop short no-space fragments when 3+ appear, or 1-2 letter fragments alongside a full sentence.
        val shortFragments = lines.count { it.length <= 4 && it.none(Char::isWhitespace) }
        val hasSentence = lines.any { it.any(Char::isWhitespace) }
        val kept = lines.filterNot { line ->
            (shortFragments >= 3 && line.length <= 4 && line.none(Char::isWhitespace)) ||
                (hasSentence && line.length <= 2 && line.all(Char::isLetter))
        }
        return kept.joinToString("\n")
    }
}
