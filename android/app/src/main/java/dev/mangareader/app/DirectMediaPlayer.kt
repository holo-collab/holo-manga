package dev.mangareader.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.media.AudioAttributes
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaPlayer
import android.media.TimedText
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.util.Log
import android.view.Surface
import org.json.JSONArray
import org.json.JSONObject
import java.nio.ByteBuffer
import java.util.Locale

/** Pure Kotlin rules & parsing helpers for [DirectMediaPlayer] (unit-testable on JVM). */
object DirectMediaRules {
    private val SUPPORTED_EXTS = setOf("mp4", "m4v", "mov", "m3u8", "webm")

    /** One parsed SRT/VTT cue with plain text (markup stripped). */
    data class SubCue(val startMs: Long, val endMs: Long, val text: String)

    /** Track metadata mapped to Holo Manga's 1000+i / 2000+i ID space. */
    data class RawTrack(val mpIndex: Int, val isSub: Boolean, val isTimedText: Boolean, val lang: String)

    /** Maps slider volume [0..1] to cubic perceptual gain matching `holo-player` (`wasapi.rs`) and `libmpv`. */
    fun cubicGain(volume: Float): Float {
        val c = volume.coerceIn(0f, 1f)
        return c * c * c
    }

    /** Returns true if [text] looks like an ASS/SSA subtitle script that requires libass. */
    fun isAssSubtitle(text: String?): Boolean {
        if (text.isNullOrBlank()) return false
        val start = text.trimStart('\uFEFF').trimStart()
        return start.contains("[Script Info]") || start.contains("[V4+ Styles]")
    }

    /** Returns true when [url] can start on direct hardware `android.media.MediaPlayer`. */
    fun isEligible(
        url: String,
        audioCount: Int,
        allowDirect: Boolean,
        activeSubText: String?,
        disabledForDebug: Boolean = false,
    ): Boolean {
        if (!allowDirect || disabledForDebug || audioCount > 0 || isAssSubtitle(activeSubText)) return false
        val trimmed = url.trim()
        if (trimmed.isEmpty()) return false
        val noFrag = trimmed.substringBefore('#').substringBefore('?')
        val lower = noFrag.lowercase(Locale.ROOT)
        val hasSupportedScheme = lower.startsWith("http://") ||
            lower.startsWith("https://") ||
            lower.startsWith("file://") ||
            lower.startsWith("content://") ||
            lower.startsWith("/")
        if (!hasSupportedScheme) return false
        val dot = lower.lastIndexOf('.')
        val slash = lower.lastIndexOf('/')
        if (dot <= slash || dot == lower.lastIndex) return false
        val ext = lower.substring(dot + 1)
        return ext in SUPPORTED_EXTS
    }

    /** Maps ISO 639-1/2 codes to display names matching `HoloAndroidVideo::language_name`. */
    fun languageName(code: String): String? = when (code.lowercase(Locale.ROOT)) {
        "ja", "jpn", "jp" -> "Japanese"
        "en", "eng" -> "English"
        "it", "ita" -> "Italian"
        "es", "spa" -> "Spanish"
        "fr", "fre", "fra" -> "French"
        "de", "ger", "deu" -> "German"
        "pt", "por" -> "Portuguese"
        "id", "ind" -> "Indonesian"
        "ru", "rus" -> "Russian"
        "ko", "kor" -> "Korean"
        "zh", "chi", "zho" -> "Chinese"
        "ar", "ara" -> "Arabic"
        else -> null
    }

    /** Builds track JSON matching `HoloAndroidVideo::format_tracks_json` (`1000+i` audio, `2000+i` sub). */
    fun formatTracksJson(
        tracks: List<RawTrack>,
        selectedAudioMpIdx: Int,
        selectedSubMpIdx: Int,
    ): String {
        val arr = JSONArray()
        var ai = 0
        var si = 0
        var selectedAudio: Any = JSONObject.NULL
        var selectedSub: Any = JSONObject.NULL
        for (t in tracks) {
            val lang = if (t.lang.equals("und", ignoreCase = true)) "" else t.lang
            val id = if (t.isSub) {
                si += 1
                2000 + si - 1
            } else {
                ai += 1
                1000 + ai - 1
            }
            val kind = if (t.isSub) "sub" else "audio"
            val label = languageName(lang) ?: "Track ${if (t.isSub) si else ai}"
            if (t.isSub && t.mpIndex == selectedSubMpIdx) selectedSub = id
            if (!t.isSub && t.mpIndex == selectedAudioMpIdx) selectedAudio = id
            arr.put(
                JSONObject()
                    .put("id", id)
                    .put("kind", kind)
                    .put("lang", lang)
                    .put("label", label),
            )
        }
        return JSONObject()
            .put("sub", selectedSub)
            .put("audio", selectedAudio)
            .put("tracks", arr)
            .toString()
    }

    /** Parses SRT or WebVTT cues into sorted [SubCue] entries; returns empty list on blank/ASS text. */
    fun parseSubtitles(raw: String): List<SubCue> {
        if (raw.isBlank() || isAssSubtitle(raw)) return emptyList()
        val lines = raw.trimStart('\uFEFF').replace("\r\n", "\n").replace('\r', '\n').split('\n')
        val out = ArrayList<SubCue>()
        var i = 0
        while (i < lines.size) {
            val line = lines[i].trim()
            val arrow = line.indexOf("-->")
            if (arrow > 0) {
                val startMs = parseTimestampMs(line.substring(0, arrow).trim())
                val endPart = line.substring(arrow + 3).trim().substringBefore(' ').substringBefore('\t')
                val endMs = parseTimestampMs(endPart)
                i += 1
                val sb = StringBuilder()
                while (i < lines.size && lines[i].isNotBlank()) {
                    if (sb.isNotEmpty()) sb.append('\n')
                    sb.append(lines[i].trim())
                    i += 1
                }
                if (startMs != null && endMs != null && endMs > startMs) {
                    val clean = stripTags(sb.toString()).trim()
                    if (clean.isNotEmpty()) {
                        out.add(SubCue(startMs, endMs, clean))
                    }
                }
            } else {
                i += 1
            }
        }
        out.sortBy { it.startMs }
        return out
    }

    /** Finds the active cue text at [posMs] and the next cue transition timestamp (or null). */
    fun cueStateAt(cues: List<SubCue>, posMs: Long): Pair<String?, Long?> {
        if (cues.isEmpty()) return null to null
        var active: String? = null
        var nextBoundary: Long? = null
        for (c in cues) {
            if (posMs >= c.startMs && posMs < c.endMs) {
                active = if (active == null) c.text else "$active\n${c.text}"
                if (nextBoundary == null || c.endMs < nextBoundary) {
                    nextBoundary = c.endMs
                }
            } else if (c.startMs > posMs) {
                if (nextBoundary == null || c.startMs < nextBoundary) {
                    nextBoundary = c.startMs
                }
                break
            }
        }
        return active to nextBoundary
    }

    private fun parseTimestampMs(token: String): Long? {
        val norm = token.trim().replace(',', '.')
        val parts = norm.split(':')
        if (parts.size !in 2..3) return null
        return try {
            val h = if (parts.size == 3) parts[0].toLong() else 0L
            val m = parts[if (parts.size == 3) 1 else 0].toLong()
            val secStr = parts.last()
            val dot = secStr.indexOf('.')
            val s = if (dot >= 0) secStr.substring(0, dot).toLong() else secStr.toLong()
            val ms = if (dot >= 0) {
                secStr.substring(dot + 1).padEnd(3, '0').take(3).toLong()
            } else {
                0L
            }
            ((h * 3600L) + (m * 60L) + s) * 1000L + ms
        } catch (_: NumberFormatException) {
            null
        }
    }

    private fun stripTags(text: String): String {
        val sb = StringBuilder(text.length)
        var i = 0
        val n = text.length
        while (i < n) {
            val c = text[i]
            if (c == '<') {
                val close = text.indexOf('>', i + 1)
                if (close > i + 1) {
                    i = close + 1
                    continue
                }
            } else if (c == '{' && i + 1 < n && text[i + 1] == '\\') {
                val close = text.indexOf('}', i + 2)
                if (close > i + 1) {
                    i = close + 1
                    continue
                }
            }
            sb.append(c)
            i += 1
        }
        return sb.toString()
    }
}

/**
 * Direct hardware `android.media.MediaPlayer` engine rendering onto `videoSurfaceView`.
 *
 * Eliminates FFmpeg CPU demux, software AAC decode, and JNI frame polling on standard
 * `.mp4`, `.m4v`, `.mov`, `.m3u8`, and `.webm` streams — unlocking Qualcomm Hexagon LPASS
 * hardware audio offload and ColorOS native video LTPO policy while keeping Holo Manga's
 * transparent UI overlay, gestures, seekbar, and SRT/VTT captions intact.
 *
 * Seamlessly fails over to `HoloAndroidVideo` (`holo-player` `MediaCodec -> SurfaceView`)
 * at the current playback position on error, unsupported track/subtitle, or upscaler/smooth toggle.
 */
class DirectMediaPlayer(
    private val context: Context,
    private val main: Handler,
    private val surfaceProvider: () -> Surface?,
    private val callbacks: Callbacks,
) {
    interface Callbacks {
        fun onOverlay(active: Boolean, w: Int, h: Int, fps: Float)
        fun onSubOverlay(w: Int, h: Int, rgba: ByteArray?, nx: Float, ny: Float, nw: Float, nh: Float)
        fun onState(playing: Boolean, buffering: Boolean, posMs: Long, durMs: Long, w: Int, h: Int)
        fun onTracks(json: String)
        fun onEnded()
        fun onFailover(
            origUrl: String,
            origHeaders: Map<String, String>,
            posMs: Long,
            paused: Boolean,
            speed: Float,
            origAudioJson: String,
        )
    }

    private var sessionId = 0
    private var mp: MediaPlayer? = null
    private var active = false
    private var prepared = false
    private var buffering = false
    private var userPaused = false
    private var hasStarted = false
    private var failoverDone = false

    private var origUrl = ""
    private var origHeaders: Map<String, String> = emptyMap()
    private var origAudioJson = "[]"
    private var initialSeekMs = 0L
    private var lastPosMs = 0L
    private var durMs = 0L
    private var videoW = 0
    private var videoH = 0
    private var videoFps = 0f
    private var pendingSpeed = 1.0f
    private var appliedSpeed = 1.0f
    private var pendingVolume = 1.0f
    private var osdVisible = false
    private var waitingForSurface = false

    private var rawTracks: List<DirectMediaRules.RawTrack> = emptyList()
    private var audioTracks: List<DirectMediaRules.RawTrack> = emptyList()
    private var subTracks: List<DirectMediaRules.RawTrack> = emptyList()
    private var selectedAudioMpIdx = -1
    private var selectedSubMpIdx = -1

    private var lastSubGen = -1L
    private var lastSubText: String? = null
    private var extCues: List<DirectMediaRules.SubCue> = emptyList()
    private var lastRenderedCue: String? = null
    private var lastTimedText: String? = null

    private val posTick = object : Runnable {
        override fun run() {
            val player = mp ?: return
            if (!active || !prepared || !osdVisible || userPaused || buffering) return
            emitState(player)
            main.postDelayed(this, 1000L)
        }
    }

    private val subTick = object : Runnable {
        override fun run() {
            if (!active || !prepared || extCues.isEmpty()) return
            updateExtSubtitleCue(currentPosMs())
        }
    }

    fun isActive(): Boolean = active

    fun shouldUse(
        url: String,
        audioCount: Int,
        allowDirect: Boolean,
        disabledForDebug: Boolean,
    ): Boolean = DirectMediaRules.isEligible(url, audioCount, allowDirect, lastSubText, disabledForDebug)

    fun start(
        url: String,
        headers: Map<String, String>,
        resumeMs: Long,
        startPaused: Boolean,
        initialSpeed: Float,
        audioJson: String,
    ) {
        stopInternal(hideOverlay = false, clearSubState = false)
        sessionId += 1
        val sid = sessionId
        active = true
        prepared = false
        buffering = true
        hasStarted = false
        failoverDone = false
        userPaused = startPaused
        origUrl = url
        origHeaders = HashMap(headers)
        origAudioJson = audioJson
        initialSeekMs = resumeMs.coerceAtLeast(0L)
        lastPosMs = initialSeekMs
        durMs = 0L
        videoW = 0
        videoH = 0
        videoFps = 0f
        pendingSpeed = initialSpeed.coerceIn(0.25f, 4.0f)
        appliedSpeed = 1.0f
        rawTracks = emptyList()
        audioTracks = emptyList()
        subTracks = emptyList()
        selectedAudioMpIdx = -1
        selectedSubMpIdx = -1
        lastRenderedCue = null
        lastTimedText = null

        val surf = surfaceProvider()
        if (surf == null || !surf.isValid) {
            waitingForSurface = true
            callbacks.onOverlay(true, 0, 0, 0f)
            Log.i(TAG, "waiting for videoSurfaceView before opening $url")
            return
        }
        waitingForSurface = false
        openPlayer(sid, surf)
    }

    fun attachSurface(surface: Surface) {
        if (!active || !surface.isValid) return
        val sid = sessionId
        val player = mp
        if (waitingForSurface && player == null) {
            waitingForSurface = false
            openPlayer(sid, surface)
            return
        }
        if (player != null) {
            try {
                player.setSurface(surface)
                if (prepared && videoW > 0 && videoH > 0) {
                    callbacks.onOverlay(true, videoW, videoH, videoFps)
                }
                if (prepared && !userPaused && !player.isPlaying) {
                    player.start()
                    applySpeedIfPlaying(player)
                    emitState(player)
                    syncTimers()
                }
            } catch (t: Throwable) {
                triggerFailover("attachSurface failed: ${t.message}")
            }
        }
    }

    fun detachSurface() {
        if (!active) return
        waitingForSurface = true
        main.removeCallbacks(posTick)
        main.removeCallbacks(subTick)
        val player = mp ?: return
        try {
            if (prepared) {
                lastPosMs = player.currentPosition.toLong().coerceAtLeast(0L)
                if (player.isPlaying) {
                    player.pause()
                }
            }
            player.setSurface(null)
        } catch (_: Throwable) {}
    }

    fun pause(paused: Boolean) {
        if (!active) return
        userPaused = paused
        val player = mp ?: return
        if (!prepared) return
        try {
            if (paused) {
                if (player.isPlaying) {
                    player.pause()
                }
                lastPosMs = player.currentPosition.toLong().coerceAtLeast(0L)
            } else {
                if (!waitingForSurface) {
                    if (!player.isPlaying) {
                        player.start()
                    }
                    applySpeedIfPlaying(player)
                }
            }
            emitState(player)
            syncTimers()
        } catch (t: Throwable) {
            triggerFailover("pause($paused) failed: ${t.message}")
        }
    }

    fun seekTo(ms: Long) {
        if (!active) return
        val target = ms.coerceAtLeast(0L)
        lastPosMs = target
        initialSeekMs = target
        val player = mp ?: return
        if (!prepared) return
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                player.seekTo(target, MediaPlayer.SEEK_CLOSEST)
            } else {
                @Suppress("DEPRECATION")
                player.seekTo(target.toInt())
            }
            emitState(player, overridePosMs = target)
            if (extCues.isNotEmpty()) {
                updateExtSubtitleCue(target)
            }
        } catch (t: Throwable) {
            triggerFailover("seekTo($target) failed: ${t.message}")
        }
    }

    fun setSpeed(speed: Float) {
        pendingSpeed = speed.coerceIn(0.25f, 4.0f)
        if (!active || !prepared) return
        val player = mp ?: return
        // Never assign PlaybackParams while paused, or Android MediaPlayer can auto-start.
        if (!userPaused && player.isPlaying) {
            applySpeedIfPlaying(player)
            if (extCues.isNotEmpty()) {
                updateExtSubtitleCue(currentPosMs())
            }
        }
    }

    fun setVolume(volume: Float) {
        pendingVolume = DirectMediaRules.cubicGain(volume)
        val player = mp ?: return
        try {
            player.setVolume(pendingVolume, pendingVolume)
        } catch (_: Throwable) {}
    }

    fun setOsdVisible(visible: Boolean) {
        if (osdVisible == visible) return
        osdVisible = visible
        if (active && prepared) {
            if (visible) {
                mp?.let { emitState(it) }
            }
            syncTimers()
        }
    }

    fun setSubtitle(subGen: Long, text: String?) {
        if (lastSubGen == subGen) return
        lastSubGen = subGen
        lastSubText = text?.takeIf { it.isNotBlank() }
        if (!active) return
        val sub = lastSubText
        if (sub == null) {
            extCues = emptyList()
            main.removeCallbacks(subTick)
            clearRenderedSubIfNeeded()
            return
        }
        if (DirectMediaRules.isAssSubtitle(sub)) {
            triggerFailover("ASS/SSA external subtitle requires libass")
            return
        }
        extCues = DirectMediaRules.parseSubtitles(sub)
        if (prepared) {
            updateExtSubtitleCue(currentPosMs())
        }
    }

    fun selectTrack(isSub: Boolean, appId: Long) {
        if (!active || !prepared) return
        val player = mp ?: return
        if (isSub) {
            if (appId < 0L) {
                if (selectedSubMpIdx >= 0) {
                    try { player.deselectTrack(selectedSubMpIdx) } catch (_: Throwable) {}
                    selectedSubMpIdx = -1
                }
                lastTimedText = null
                if (extCues.isEmpty()) clearRenderedSubIfNeeded()
                emitTracks()
                return
            }
            val pos = (appId - 2000L).toInt()
            val target = subTracks.getOrNull(pos) ?: return
            if (!target.isTimedText) {
                triggerFailover("Embedded subtitle track type requires holo-player")
                return
            }
            try {
                player.selectTrack(target.mpIndex)
                selectedSubMpIdx = target.mpIndex
                emitTracks()
            } catch (t: Throwable) {
                triggerFailover("selectTrack(sub=${target.mpIndex}) failed: ${t.message}")
            }
        } else {
            val pos = (appId - 1000L).toInt()
            val target = audioTracks.getOrNull(pos) ?: return
            try {
                player.selectTrack(target.mpIndex)
                selectedAudioMpIdx = target.mpIndex
                emitTracks()
            } catch (t: Throwable) {
                triggerFailover("selectTrack(audio=${target.mpIndex}) failed: ${t.message}")
            }
        }
    }

    fun failoverNow(reason: String) {
        if (!active) return
        triggerFailover(reason)
    }

    fun stop(hideOverlay: Boolean) {
        stopInternal(hideOverlay = hideOverlay, clearSubState = true)
    }

    private fun stopInternal(hideOverlay: Boolean, clearSubState: Boolean) {
        sessionId += 1
        main.removeCallbacks(posTick)
        main.removeCallbacks(subTick)
        active = false
        prepared = false
        buffering = false
        waitingForSurface = false
        hasStarted = false
        val player = mp
        mp = null
        if (player != null) {
            try { player.setSurface(null) } catch (_: Throwable) {}
            try { player.release() } catch (_: Throwable) {}
        }
        if (clearSubState) {
            lastSubGen = -1L
            lastSubText = null
            extCues = emptyList()
        }
        lastTimedText = null
        if (lastRenderedCue != null) {
            lastRenderedCue = null
            callbacks.onSubOverlay(0, 0, null, 0f, 0f, 0f, 0f)
        }
        if (hideOverlay) {
            callbacks.onOverlay(false, 0, 0, 0f)
        }
    }

    private fun openPlayer(sid: Int, surf: Surface) {
        val player = MediaPlayer()
        mp = player
        try {
            val attrBuilder = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                attrBuilder.setAllowedCapturePolicy(AudioAttributes.ALLOW_CAPTURE_BY_NONE)
            }
            if (Build.VERSION.SDK_INT >= 32) {
                attrBuilder.setSpatializationBehavior(AudioAttributes.SPATIALIZATION_BEHAVIOR_NEVER)
            }
            player.setAudioAttributes(attrBuilder.build())
            player.setSurface(surf)
            player.setVolume(pendingVolume, pendingVolume)

            val url = origUrl
            when {
                url.startsWith("http://") || url.startsWith("https://") -> {
                    if (origHeaders.isEmpty()) {
                        player.setDataSource(context, Uri.parse(url))
                    } else {
                        player.setDataSource(context, Uri.parse(url), origHeaders)
                    }
                }
                url.startsWith("content://") -> player.setDataSource(context, Uri.parse(url))
                url.startsWith("file://") -> player.setDataSource(Uri.parse(url).path ?: url.removePrefix("file://"))
                else -> player.setDataSource(url)
            }

            player.setOnPreparedListener { p ->
                if (sid != sessionId || mp !== p) return@setOnPreparedListener
                prepared = true
                buffering = false
                durMs = p.duration.toLong().coerceAtLeast(0L)
                videoW = p.videoWidth.coerceAtLeast(0)
                videoH = p.videoHeight.coerceAtLeast(0)
                inspectTracksAndFps(sid, p)
                callbacks.onOverlay(true, videoW, videoH, videoFps)
                if (initialSeekMs > 0L) {
                    try {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                            p.seekTo(initialSeekMs, MediaPlayer.SEEK_CLOSEST)
                        } else {
                            @Suppress("DEPRECATION")
                            p.seekTo(initialSeekMs.toInt())
                        }
                    } catch (_: Throwable) {}
                }
                if (!userPaused && !waitingForSurface) {
                    p.start()
                    hasStarted = true
                    applySpeedIfPlaying(p)
                }
                emitState(p, overridePosMs = if (initialSeekMs > 0L) initialSeekMs else null)
                emitTracks()
                if (extCues.isNotEmpty()) {
                    updateExtSubtitleCue(currentPosMs())
                }
                syncTimers()
                Log.i(TAG, "prepared ${videoW}x${videoH} fps=$videoFps dur=${durMs}ms url=${url.take(120)}")
            }

            player.setOnVideoSizeChangedListener { p, width, height ->
                if (sid != sessionId || mp !== p) return@setOnVideoSizeChangedListener
                if (width > 0 && height > 0 && (width != videoW || height != videoH)) {
                    videoW = width
                    videoH = height
                    callbacks.onOverlay(true, videoW, videoH, videoFps)
                    if (prepared) emitState(p)
                }
            }

            player.setOnInfoListener { p, what, extra ->
                if (sid != sessionId || mp !== p) return@setOnInfoListener false
                when (what) {
                    MediaPlayer.MEDIA_INFO_BUFFERING_START -> {
                        buffering = true
                        emitState(p)
                        syncTimers()
                        true
                    }
                    MediaPlayer.MEDIA_INFO_BUFFERING_END -> {
                        buffering = false
                        emitState(p)
                        syncTimers()
                        true
                    }
                    MediaPlayer.MEDIA_INFO_VIDEO_RENDERING_START -> {
                        buffering = false
                        hasStarted = true
                        emitState(p)
                        syncTimers()
                        Log.i(TAG, "first frame rendered ${videoW}x${videoH} fps=$videoFps")
                        true
                    }
                    else -> {
                        if (what == MediaPlayer.MEDIA_INFO_UNSUPPORTED_SUBTITLE ||
                            what == MediaPlayer.MEDIA_INFO_SUBTITLE_TIMED_OUT
                        ) {
                            Log.w(TAG, "subtitle info=$what extra=$extra")
                        }
                        false
                    }
                }
            }

            player.setOnCompletionListener { p ->
                if (sid != sessionId || mp !== p) return@setOnCompletionListener
                main.removeCallbacks(posTick)
                main.removeCallbacks(subTick)
                lastPosMs = durMs
                callbacks.onEnded()
            }

            player.setOnTimedTextListener { p, text: TimedText? ->
                if (sid != sessionId || mp !== p) return@setOnTimedTextListener
                if (extCues.isNotEmpty()) return@setOnTimedTextListener
                val cue = text?.text?.trim()?.takeIf { it.isNotEmpty() }
                if (cue != lastTimedText) {
                    lastTimedText = cue
                    renderSubtitleCue(cue)
                }
            }

            player.setOnErrorListener { p, what, extra ->
                if (sid != sessionId || mp !== p) return@setOnErrorListener true
                triggerFailover("MediaPlayer error what=$what extra=$extra")
                true
            }

            Log.i(TAG, "prepareAsync url=${url.take(120)} headers=${origHeaders.size}")
            player.prepareAsync()
        } catch (t: Throwable) {
            triggerFailover("openPlayer failed: ${t.message}")
        }
    }

    private fun inspectTracksAndFps(sid: Int, p: MediaPlayer) {
        val raw = ArrayList<DirectMediaRules.RawTrack>()
        var detectedFps = 0f
        try {
            val info = p.trackInfo
            for (i in info.indices) {
                val ti = info[i]
                when (ti.trackType) {
                    MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_VIDEO -> {
                        val fmt = ti.format
                        if (fmt != null && fmt.containsKey(MediaFormat.KEY_FRAME_RATE)) {
                            detectedFps = readFrameRate(fmt)
                        }
                    }
                    MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO -> {
                        raw.add(DirectMediaRules.RawTrack(i, isSub = false, isTimedText = false, lang = ti.language ?: ""))
                    }
                    MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_TIMEDTEXT -> {
                        raw.add(DirectMediaRules.RawTrack(i, isSub = true, isTimedText = true, lang = ti.language ?: ""))
                    }
                    MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_SUBTITLE -> {
                        raw.add(DirectMediaRules.RawTrack(i, isSub = true, isTimedText = false, lang = ti.language ?: ""))
                    }
                }
            }
            selectedAudioMpIdx = try {
                p.getSelectedTrack(MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_AUDIO)
            } catch (_: Throwable) { -1 }
            selectedSubMpIdx = try {
                p.getSelectedTrack(MediaPlayer.TrackInfo.MEDIA_TRACK_TYPE_TIMEDTEXT)
            } catch (_: Throwable) { -1 }
        } catch (t: Throwable) {
            Log.w(TAG, "trackInfo failed: ${t.message}")
        }
        rawTracks = raw
        audioTracks = raw.filter { !it.isSub }
        subTracks = raw.filter { it.isSub }
        if (selectedAudioMpIdx < 0 && audioTracks.isNotEmpty()) {
            selectedAudioMpIdx = audioTracks[0].mpIndex
        }
        if (detectedFps > 1f) {
            videoFps = detectedFps
        } else if (origUrl.startsWith("/") || origUrl.startsWith("file://") || origUrl.startsWith("content://")) {
            probeLocalFps(sid, origUrl)
        }
    }

    private fun readFrameRate(fmt: MediaFormat): Float = try {
        fmt.getFloat(MediaFormat.KEY_FRAME_RATE)
    } catch (_: Throwable) {
        try { fmt.getInteger(MediaFormat.KEY_FRAME_RATE).toFloat() } catch (_: Throwable) { 0f }
    }

    private fun probeLocalFps(sid: Int, url: String) {
        Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND)
            val ex = MediaExtractor()
            var fps = 0f
            try {
                when {
                    url.startsWith("content://") -> ex.setDataSource(context, Uri.parse(url), null)
                    url.startsWith("file://") -> ex.setDataSource(Uri.parse(url).path ?: url.removePrefix("file://"))
                    else -> ex.setDataSource(url)
                }
                for (i in 0 until ex.trackCount) {
                    val fmt = ex.getTrackFormat(i)
                    val mime = fmt.getString(MediaFormat.KEY_MIME) ?: continue
                    if (mime.startsWith("video/") && fmt.containsKey(MediaFormat.KEY_FRAME_RATE)) {
                        fps = readFrameRate(fmt)
                        if (fps > 1f) break
                    }
                }
            } catch (_: Throwable) {
            } finally {
                try { ex.release() } catch (_: Throwable) {}
            }
            if (fps > 1f) {
                main.post {
                    if (sid == sessionId && active && kotlin.math.abs(videoFps - fps) > 0.05f) {
                        videoFps = fps
                        callbacks.onOverlay(true, videoW, videoH, videoFps)
                        Log.i(TAG, "probed local video fps=$videoFps")
                    }
                }
            }
        }, "holo-mp-fps").start()
    }

    private fun applySpeedIfPlaying(p: MediaPlayer) {
        if (kotlin.math.abs(appliedSpeed - pendingSpeed) <= 0.005f) return
        try {
            val params = p.playbackParams
            params.speed = pendingSpeed
            p.playbackParams = params
            appliedSpeed = pendingSpeed
        } catch (t: Throwable) {
            Log.w(TAG, "setPlaybackParams(speed=$pendingSpeed) failed: ${t.message}")
        }
    }

    private fun syncTimers() {
        main.removeCallbacks(posTick)
        if (active && prepared && osdVisible && !userPaused && !buffering && !waitingForSurface) {
            main.postDelayed(posTick, 1000L)
        }
        main.removeCallbacks(subTick)
        if (active && prepared && extCues.isNotEmpty() && !userPaused && !buffering && !waitingForSurface) {
            updateExtSubtitleCue(currentPosMs())
        }
    }

    private fun currentPosMs(): Long {
        val player = mp ?: return lastPosMs
        return if (prepared) {
            try {
                player.currentPosition.toLong().coerceAtLeast(0L).also { lastPosMs = it }
            } catch (_: Throwable) {
                lastPosMs
            }
        } else {
            lastPosMs
        }
    }

    private fun emitState(p: MediaPlayer, overridePosMs: Long? = null) {
        val pos = overridePosMs ?: try {
            p.currentPosition.toLong().coerceAtLeast(0L).also { lastPosMs = it }
        } catch (_: Throwable) {
            lastPosMs
        }
        val playing = !userPaused && (try { p.isPlaying } catch (_: Throwable) { false })
        callbacks.onState(playing, buffering, pos, durMs, videoW, videoH)
    }

    private fun emitTracks() {
        val json = DirectMediaRules.formatTracksJson(rawTracks, selectedAudioMpIdx, selectedSubMpIdx)
        callbacks.onTracks(json)
    }

    private fun updateExtSubtitleCue(posMs: Long) {
        main.removeCallbacks(subTick)
        val (cue, nextBoundary) = DirectMediaRules.cueStateAt(extCues, posMs)
        if (cue != lastRenderedCue) {
            renderSubtitleCue(cue)
        }
        if (nextBoundary != null && !userPaused && !buffering && !waitingForSurface) {
            val speed = pendingSpeed.coerceAtLeast(0.25f)
            val delayMs = ((nextBoundary - posMs) / speed).toLong().coerceIn(16L, 60_000L)
            main.postDelayed(subTick, delayMs)
        }
    }

    private fun clearRenderedSubIfNeeded() {
        if (lastRenderedCue != null) {
            lastRenderedCue = null
            callbacks.onSubOverlay(0, 0, null, 0f, 0f, 0f, 0f)
        }
    }

    private fun renderSubtitleCue(cue: String?) {
        if (cue.isNullOrBlank()) {
            clearRenderedSubIfNeeded()
            return
        }
        if (cue == lastRenderedCue) return
        lastRenderedCue = cue
        val refW = videoW.takeIf { it > 0 } ?: 1280
        val refH = videoH.takeIf { it > 0 } ?: 720
        val canvasW = refW.coerceIn(640, 1280)
        val maxTextW = (canvasW * 0.90f).toInt().coerceAtLeast(200)
        val textSize = (canvasW * 0.036f).coerceIn(22f, 52f)
        val strokeW = (textSize * 0.14f).coerceIn(3f, 7f)

        val fillPaint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            this.textSize = textSize
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
            style = Paint.Style.FILL
        }
        val strokePaint = TextPaint(fillPaint).apply {
            color = Color.argb(235, 0, 0, 0)
            style = Paint.Style.STROKE
            strokeWidth = strokeW
            strokeJoin = Paint.Join.ROUND
        }

        val strokeLayout = StaticLayout.Builder.obtain(cue, 0, cue.length, strokePaint, maxTextW)
            .setAlignment(Layout.Alignment.ALIGN_CENTER)
            .setIncludePad(false)
            .build()
        val fillLayout = StaticLayout.Builder.obtain(cue, 0, cue.length, fillPaint, maxTextW)
            .setAlignment(Layout.Alignment.ALIGN_CENTER)
            .setIncludePad(false)
            .build()

        var minX = maxTextW.toFloat()
        var maxX = 0f
        for (line in 0 until fillLayout.lineCount) {
            minX = minOf(minX, fillLayout.getLineLeft(line))
            maxX = maxOf(maxX, fillLayout.getLineRight(line))
        }
        if (maxX <= minX) {
            clearRenderedSubIfNeeded()
            return
        }
        val pad = strokeW.toInt() + 4
        val cropW = (maxX - minX).toInt() + pad * 2
        val cropH = fillLayout.height + pad * 2
        if (cropW <= 0 || cropH <= 0) {
            clearRenderedSubIfNeeded()
            return
        }

        val bmp = Bitmap.createBitmap(cropW, cropH, Bitmap.Config.ARGB_8888)
        try {
            val canvas = Canvas(bmp)
            canvas.translate(-minX + pad.toFloat(), pad.toFloat())
            strokeLayout.draw(canvas)
            fillLayout.draw(canvas)
            val buf = ByteBuffer.allocate(cropW * cropH * 4)
            bmp.copyPixelsToBuffer(buf)
            val nw = (cropW.toFloat() / canvasW.toFloat()).coerceIn(0.05f, 0.96f)
            val scaleH = refW.toFloat() / canvasW.toFloat()
            val nh = ((cropH.toFloat() * scaleH) / refH.toFloat()).coerceIn(0.02f, 0.45f)
            val nx = ((1f - nw) * 0.5f).coerceIn(0f, 1f - nw)
            val ny = (0.935f - nh).coerceIn(0.05f, 0.98f - nh)
            callbacks.onSubOverlay(cropW, cropH, buf.array(), nx, ny, nw, nh)
        } finally {
            bmp.recycle()
        }
    }

    private fun triggerFailover(reason: String) {
        if (failoverDone) return
        failoverDone = true
        val posMs = currentPosMs()
        val paused = userPaused
        val speed = pendingSpeed
        val url = origUrl
        val headers = HashMap(origHeaders)
        val audioJson = origAudioJson
        Log.w(TAG, "failover to holo-player at ${posMs}ms (paused=$paused speed=$speed): $reason")
        stopInternal(hideOverlay = false, clearSubState = false)
        callbacks.onFailover(url, headers, posMs, paused, speed, audioJson)
    }

    companion object {
        private const val TAG = "HoloDirectMP"
    }
}
