package dev.mangareader.app

import android.content.Context
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.graphics.SurfaceTexture
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Log
import android.view.Surface
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.text.CueGroup
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory

/**
 * The anime player's engine: Media3 ExoPlayer decoding in hardware into a
 * SurfaceTexture built on the OES texture Rust created; Rust latches each frame with
 * [updateTexture] on its GL thread and draws it. (Samsung's built-in MediaPlayer
 * fails on AnimePahe's HLS while playing the same pieces as plain files, so the
 * player uses ExoPlayer; addresses come from [StreamProxy], which adds headers.)
 * All ExoPlayer calls run on the main thread.
 */
class PlayerHost(
    private val context: Context,
    private val onState: (playing: Boolean, buffering: Boolean, posMs: Long, durMs: Long, w: Int, h: Int) -> Unit,
    private val onError: (String) -> Unit,
    private val onCompleted: () -> Unit,
    private val onFrame: () -> Unit,
    /** The video's own frame rate once known, or 0. */
    private val onFrameRate: (Float) -> Unit = {},
    /** The subtitle and sound tracks inside the file, as JSON ([FileTracks.json]); sent when they change. */
    private val onFileTracks: (String) -> Unit = {},
    /** The text of the subtitle cue on screen, "" when there is none. The app draws it itself. */
    private val onCue: (String) -> Unit = {},
) {
    private val main = Handler(Looper.getMainLooper())
    private val frameThread = HandlerThread("holo-video-frames").apply { start() }
    private val frameHandler = Handler(frameThread.looper)
    private val texLock = Any()
    private var surfaceTex: SurfaceTexture? = null
    private var surface: Surface? = null
    private var player: ExoPlayer? = null
    private var videoW = 0
    private var videoH = 0
    private var frameRate = 0f
    private var pending: (() -> Unit)? = null
    @Volatile private var playingNow = false
    private var currentUrl = ""
    /** The software AV1 player, once this video needed it. */
    private var av1: Av1FallbackPlayer? = null
    private var av1Tried = false
    private val probeThread = HandlerThread("holo-av1-probe").apply { start() }
    private val probeHandler = Handler(probeThread.looper)

    val isPlaying: Boolean get() = av1?.isPlaying ?: playingNow

    private val ticker = object : Runnable {
        override fun run() {
            val p = player ?: return
            report(p)
            retakeFocusAfterCall(p)
            main.postDelayed(this, 500)
        }
    }

    /** Rust's GL thread made (or remade) the OES texture. */
    fun onTextureReady(texId: Int) {
        synchronized(texLock) {
            surface?.release()
            surfaceTex?.release()
            val st = SurfaceTexture(texId)
            st.setOnFrameAvailableListener({ onFrame() }, frameHandler)
            surfaceTex = st
            surface = Surface(st)
        }
        main.post {
            val run = pending
            pending = null
            if (run != null) run() else synchronized(texLock) { player?.setVideoSurface(surface) }
        }
    }

    /** GL thread only: latch the newest frame and its transform. */
    fun updateTexture(out: FloatArray): Boolean = synchronized(texLock) {
        val st = surfaceTex ?: return false
        try {
            st.updateTexImage()
            st.getTransformMatrix(out)
            true
        } catch (_: RuntimeException) {
            false
        }
    }

    fun play(url: String, resumeMs: Long, sound: List<String> = emptyList()) {
        main.post { start(url, resumeMs, sound) }
    }

    private fun start(url: String, resumeMs: Long, sound: List<String> = emptyList()) {
        synchronized(texLock) {
            if (surface == null) {
                pending = { start(url, resumeMs, sound) }
                return
            }
        }
        release()
        currentUrl = url
        av1Tried = false
        onState(false, true, resumeMs, 0, videoW, videoH)
        // ON, not PREFER: the phone's own sound decoder goes first (hardware where it has one);
        // the bundled FFmpeg decoder only takes formats the phone cannot play (ac3, eac3, dts, truehd).
        val renderers = DefaultRenderersFactory(context)
            .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON)
        val builder = ExoPlayer.Builder(context, renderers)
        // The Torrentio add-on's own address (this phone): a part of the video that has not arrived yet is
        // waited for, so the read limit is long (the default few seconds would call a slow swarm a failure).
        // Also keep a larger ExoPlayer buffer ahead so brief peer stalls do not interrupt playback.
        if (TorrentioRoute.of(context).ownsUrl(url)) {
            val http = DefaultHttpDataSource.Factory()
                .setConnectTimeoutMs(10_000)
                .setReadTimeoutMs(TorrentioRoute.READ_LIMIT_MS)
            val loadControl = androidx.media3.exoplayer.DefaultLoadControl.Builder()
                .setBufferDurationsMs(30_000, 120_000, 2_500, 8_000)
                .setPrioritizeTimeOverSizeThresholds(true)
                .build()
            builder
                .setMediaSourceFactory(DefaultMediaSourceFactory(DefaultDataSource.Factory(context, http)))
                .setLoadControl(loadControl)
        }
        val p = builder.build()
        player = p
        // The player does not manage the sound focus itself: [CallFocusRule] decides, so a video call
        // in another app (which takes the focus) does not stop the video.
        p.setAudioAttributes(
            AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(),
            false,
        )
        p.setHandleAudioBecomingNoisy(true)
        synchronized(texLock) { p.setVideoSurface(surface) }
        p.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                report(p)
                if (state == Player.STATE_ENDED) onCompleted()
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) = report(p)

            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                if (player !== p || stoppedForFocus) return
                if (playWhenReady) takeFocus(p) else giveUpFocus()
            }

            override fun onVideoSizeChanged(size: VideoSize) {
                if (size.width > 0 && size.height > 0) {
                    videoW = (size.width * size.pixelWidthHeightRatio).toInt()
                    videoH = size.height
                    report(p)
                }
            }

            override fun onTracksChanged(tracks: Tracks) {
                val video = tracks.groups.filter { it.type == C.TRACK_TYPE_VIDEO }.flatMap { g ->
                    (0 until g.length).map { g.getTrackFormat(it).sampleMimeType.orEmpty() to g.isTrackSupported(it) }
                }
                if (player === p && needsAv1Fallback(video)) switchToAv1(p)
                if (player === p) {
                    val json = FileTracks.json(rawTracks(tracks))
                    Log.i(TAG, "tracks in the file: $json")
                    onFileTracks(json)
                }
            }

            override fun onCues(cueGroup: CueGroup) {
                if (player === p) {
                    val text = FileTracks.cueText(cueGroup.cues.map { if (it.bitmap == null) it.text else null })
                    Log.d(TAG, "cue at ${p.currentPosition} ms: ${text.length} characters")
                    onCue(text)
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                Log.e(TAG, "Playback failed for ${LogSafe.address(url)} (ends in ${LogSafe.ending(url)}): ${error.errorCodeName}, ${error.cause?.javaClass?.simpleName}")
                playingNow = false
                if (player === p && !av1Tried && error.errorCode in DECODER_ERRORS) {
                    switchToAv1(p, error)
                    return
                }
                onError(PlayWords.forError(error.errorCodeName))
            }
        })
        val item = MediaItem.Builder().setUri(url).apply {
            if (url.substringBefore('?').endsWith(".m3u8")) setMimeType(MimeTypes.APPLICATION_M3U8)
        }.build()
        if (sound.isEmpty()) {
            p.setMediaItem(item, resumeMs.coerceAtLeast(0))
        } else {
            // The source lists its sound as separate playlists: they play together with the picture, in step.
            val factory = DefaultMediaSourceFactory(context)
            val sources = listOf(factory.createMediaSource(item)) + sound.map { factory.createMediaSource(MediaItem.fromUri(it)) }
            p.setMediaSource(androidx.media3.exoplayer.source.MergingMediaSource(*sources.toTypedArray()), resumeMs.coerceAtLeast(0))
        }
        p.playWhenReady = true
        p.prepare()
        main.removeCallbacks(ticker)
        main.post(ticker)
    }

    /**
     * This phone can't decode the video's AV1 track: look at the file off the main
     * thread and, if it is AV1, hand it to the software decoder at the same spot.
     * [error] is reported instead when the file turns out not to be AV1.
     */
    private fun switchToAv1(p: ExoPlayer, error: PlaybackException? = null) {
        if (av1Tried) return
        av1Tried = true
        val url = currentUrl
        val posMs = p.currentPosition
        main.removeCallbacks(ticker)
        giveUpFocus()
        p.release()
        player = null
        playingNow = false
        probeHandler.post {
            var w = 0
            var h = 0
            var durMs = 0L
            val ex = android.media.MediaExtractor()
            try {
                ex.setDataSource(url)
                for (i in 0 until ex.trackCount) {
                    val f = ex.getTrackFormat(i)
                    if (Av1Native.isAv1(f.getString(android.media.MediaFormat.KEY_MIME))) {
                        w = if (f.containsKey(android.media.MediaFormat.KEY_WIDTH)) f.getInteger(android.media.MediaFormat.KEY_WIDTH) else 1920
                        h = if (f.containsKey(android.media.MediaFormat.KEY_HEIGHT)) f.getInteger(android.media.MediaFormat.KEY_HEIGHT) else 1080
                        if (f.containsKey(android.media.MediaFormat.KEY_DURATION)) durMs = f.getLong(android.media.MediaFormat.KEY_DURATION) / 1000
                        break
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "AV1 probe failed for ${LogSafe.address(url)}: ${e.javaClass.simpleName}")
            } finally {
                try { ex.release() } catch (_: RuntimeException) {}
            }
            main.post {
                if (currentUrl != url) return@post
                if (w <= 0) {
                    onError(if (error != null) PlayWords.forError(error.errorCodeName) else PlayWords.AV1_FAILED)
                    return@post
                }
                videoW = w
                videoH = h
                val a = Av1FallbackPlayer(url, w, h, durMs, posMs, onState, onCompleted)
                if (a.start()) {
                    av1 = a
                    Log.i(TAG, "AV1 software decoding ${w}x$h")
                } else {
                    onError(PlayWords.AV1_FAILED)
                }
            }
        }
    }

    /** The file's subtitle and sound tracks as the app's rules read them. */
    private fun rawTracks(tracks: Tracks): List<FileTracks.Raw> =
        tracks.groups.withIndex().filter { it.value.type == C.TRACK_TYPE_TEXT || it.value.type == C.TRACK_TYPE_AUDIO }.flatMap { (gi, g) ->
            (0 until g.length).map { ti ->
                val f = g.getTrackFormat(ti)
                FileTracks.Raw(
                    kind = if (g.type == C.TRACK_TYPE_TEXT) FileTracks.SUB else FileTracks.AUDIO,
                    id = FileTracks.id(gi, ti),
                    lang = f.language.orEmpty().takeIf { it != C.LANGUAGE_UNDETERMINED } ?: "",
                    label = f.label.orEmpty(),
                    selected = g.isTrackSelected(ti),
                    mime = f.sampleMimeType.orEmpty(),
                    supported = g.isTrackSupported(ti),
                    codecs = f.codecs.orEmpty(),
                )
            }
        }

    /** Show one of the file's subtitle tracks (or none, id -1), or play one of its sound tracks. */
    fun setFileTrack(kind: Int, id: Long) {
        main.post {
            val p = player ?: return@post
            val type = if (FileTracks.kindOf(kind) == FileTracks.SUB) C.TRACK_TYPE_TEXT else C.TRACK_TYPE_AUDIO
            val params = p.trackSelectionParameters.buildUpon()
            val want = FileTracks.idOrNull(id)
            val group = want?.let { p.currentTracks.groups.getOrNull(FileTracks.groupOf(it)) }?.takeIf { it.type == type }
            if (want == null || group == null) {
                if (type == C.TRACK_TYPE_TEXT) {
                    params.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
                    onCue("")
                }
            } else {
                params.setTrackTypeDisabled(type, false)
                params.setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, listOf(FileTracks.trackOf(want))))
            }
            p.trackSelectionParameters = params.build()
        }
    }

    private fun report(p: ExoPlayer) {
        val dur = p.duration.takeIf { it != C.TIME_UNSET } ?: 0L
        playingNow = p.isPlaying
        val fps = p.videoFormat?.frameRate?.takeIf { it > 0f } ?: 0f
        if (fps != frameRate) {
            frameRate = fps
            onFrameRate(fps)
        }
        onState(p.isPlaying, p.playbackState == Player.STATE_BUFFERING, p.currentPosition, dur, videoW, videoH)
    }

    // --- sound focus ---
    private val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var focusRequest: AudioFocusRequest? = null
    /** We stopped because of an interruption and carry on when the focus is back. */
    private var pausedUntilBack = false
    /** Set while our own focus-driven stop runs, so that stop is not taken for the viewer's. */
    private var stoppedForFocus = false

    private fun takeFocus(p: ExoPlayer) {
        val req = focusRequest ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                android.media.AudioAttributes.Builder()
                    .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                    .setContentType(android.media.AudioAttributes.CONTENT_TYPE_MOVIE).build(),
            )
            .setOnAudioFocusChangeListener({ change -> onFocusChange(change) }, main)
            .build().also { focusRequest = it }
        val granted = audio.requestAudioFocus(req) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        val mode = audio.mode
        Log.i(TAG, "sound focus asked: granted=$granted soundMode=$mode")
        pausedUntilBack = false
        p.volume = 1f
        if (!CallFocusRule.mayPlay(granted, mode)) {
            stoppedForFocus = true
            p.playWhenReady = false
            stoppedForFocus = false
            report(p)
        }
    }

    /**
     * A video call took the focus for good and the video played on. The phone forgot us then, so once the call is
     * over we ask again, quietly: otherwise another app starting later would not stop the video.
     */
    private var lostToCall = false

    private fun retakeFocusAfterCall(p: ExoPlayer) {
        if (!lostToCall || audio.mode == AudioManager.MODE_IN_COMMUNICATION) return
        lostToCall = false
        if (p.playWhenReady) takeFocus(p)
    }

    private fun giveUpFocus() {
        lostToCall = false
        pausedUntilBack = false
        focusRequest?.let { audio.abandonAudioFocusRequest(it) }
        focusRequest = null
    }

    private fun onFocusChange(change: Int) {
        val p = player ?: return
        val mode = audio.mode
        val action = CallFocusRule.onFocusChange(change, mode)
        Log.i(TAG, "sound focus change=$change soundMode=$mode -> $action")
        when (action) {
            CallFocusRule.Action.KEEP_PLAYING -> if (change == AudioManager.AUDIOFOCUS_LOSS) lostToCall = true
            CallFocusRule.Action.DUCK -> p.volume = 0.2f
            CallFocusRule.Action.RESTORE -> {
                p.volume = 1f
                if (pausedUntilBack) {
                    pausedUntilBack = false
                    p.playWhenReady = true
                    report(p)
                }
            }
            CallFocusRule.Action.PAUSE, CallFocusRule.Action.PAUSE_UNTIL_BACK -> {
                val back = action == CallFocusRule.Action.PAUSE_UNTIL_BACK
                if (p.playWhenReady) {
                    stoppedForFocus = true
                    p.playWhenReady = false
                    stoppedForFocus = false
                }
                if (back) pausedUntilBack = true else giveUpFocus()
                report(p)
            }
        }
    }

    fun pause() {
        main.post {
            av1?.setPaused(true)
            player?.let { it.playWhenReady = false; report(it) }
        }
    }

    fun resume() {
        main.post {
            av1?.setPaused(false)
            player?.let { it.playWhenReady = true; report(it) }
        }
    }

    fun seekTo(ms: Long) {
        main.post {
            av1?.seekTo(ms)
            player?.let { it.seekTo(ms.coerceAtLeast(0)); report(it) }
        }
    }

    fun setSpeed(speed: Float) {
        main.post {
            av1?.setSpeed(speed)
            player?.playbackParameters = PlaybackParameters(speed)
        }
    }

    /** Position and length right now (main thread only), for saving on exit. */
    fun snapshot(): Pair<Long, Long> {
        av1?.let { return Pair(it.currentPosMs, 0L) }
        val p = player ?: return Pair(-1L, 0L)
        val dur = p.duration.takeIf { it != C.TIME_UNSET } ?: 0L
        return Pair(p.currentPosition, dur)
    }

    fun stop() {
        main.post { release() }
    }

    private fun release() {
        main.removeCallbacks(ticker)
        pending = null
        playingNow = false
        currentUrl = ""
        av1?.let { a -> av1 = null; probeHandler.post { a.stop() } }
        val p = player
        player = null
        videoW = 0
        videoH = 0
        if (frameRate != 0f) {
            frameRate = 0f
            onFrameRate(0f)
        }
        giveUpFocus()
        p?.release()
    }

    companion object {
        private const val TAG = "HoloPlayer"

        private val DECODER_ERRORS = setOf(
            PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
            PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
            PlaybackException.ERROR_CODE_DECODING_FAILED,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
        )

        /**
         * ExoPlayer plays sound only when no video track can be decoded. Switch to the
         * software decoder when that happens and one of the tracks is AV1.
         * [videoTracks] is (sample MIME type, the phone can decode it).
         */
        fun needsAv1Fallback(videoTracks: List<Pair<String, Boolean>>): Boolean =
            videoTracks.any { Av1Native.isAv1(it.first) && !it.second } && videoTracks.none { it.second }
    }
}
