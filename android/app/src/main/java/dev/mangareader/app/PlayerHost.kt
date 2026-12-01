package dev.mangareader.app

import android.content.Context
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
import androidx.media3.common.VideoSize
import androidx.media3.exoplayer.ExoPlayer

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
    private var pending: (() -> Unit)? = null
    @Volatile private var playingNow = false

    val isPlaying: Boolean get() = playingNow

    private val ticker = object : Runnable {
        override fun run() {
            val p = player ?: return
            report(p)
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

    fun play(url: String, resumeMs: Long) {
        main.post { start(url, resumeMs) }
    }

    private fun start(url: String, resumeMs: Long) {
        synchronized(texLock) {
            if (surface == null) {
                pending = { start(url, resumeMs) }
                return
            }
        }
        release()
        onState(false, true, resumeMs, 0, videoW, videoH)
        val p = ExoPlayer.Builder(context).build()
        player = p
        p.setAudioAttributes(
            AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(),
            true,
        )
        p.setHandleAudioBecomingNoisy(true)
        synchronized(texLock) { p.setVideoSurface(surface) }
        p.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                report(p)
                if (state == Player.STATE_ENDED) onCompleted()
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) = report(p)

            override fun onVideoSizeChanged(size: VideoSize) {
                if (size.width > 0 && size.height > 0) {
                    videoW = (size.width * size.pixelWidthHeightRatio).toInt()
                    videoH = size.height
                    report(p)
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                Log.e(TAG, "Playback failed for $url", error)
                playingNow = false
                onError("${error.errorCodeName.removePrefix("ERROR_CODE_").lowercase().replace('_', ' ')} — try another server")
            }
        })
        val item = MediaItem.Builder().setUri(url).apply {
            if (url.substringBefore('?').endsWith(".m3u8")) setMimeType(MimeTypes.APPLICATION_M3U8)
        }.build()
        p.setMediaItem(item, resumeMs.coerceAtLeast(0))
        p.playWhenReady = true
        p.prepare()
        main.removeCallbacks(ticker)
        main.post(ticker)
    }

    private fun report(p: ExoPlayer) {
        val dur = p.duration.takeIf { it != C.TIME_UNSET } ?: 0L
        playingNow = p.isPlaying
        onState(p.isPlaying, p.playbackState == Player.STATE_BUFFERING, p.currentPosition, dur, videoW, videoH)
    }

    fun pause() = main.post { player?.let { it.playWhenReady = false; report(it) } }

    fun resume() = main.post { player?.let { it.playWhenReady = true; report(it) } }

    fun seekTo(ms: Long) = main.post { player?.let { it.seekTo(ms.coerceAtLeast(0)); report(it) } }

    fun setSpeed(speed: Float) = main.post { player?.playbackParameters = PlaybackParameters(speed) }

    /** Position and length right now (main thread only), for saving on exit. */
    fun snapshot(): Pair<Long, Long> {
        val p = player ?: return Pair(-1L, 0L)
        val dur = p.duration.takeIf { it != C.TIME_UNSET } ?: 0L
        return Pair(p.currentPosition, dur)
    }

    fun stop() = main.post { release() }

    private fun release() {
        main.removeCallbacks(ticker)
        pending = null
        playingNow = false
        val p = player
        player = null
        videoW = 0
        videoH = 0
        p?.release()
    }

    companion object {
        private const val TAG = "HoloPlayer"
    }
}
