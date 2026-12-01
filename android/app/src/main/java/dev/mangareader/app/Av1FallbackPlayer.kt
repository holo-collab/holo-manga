package dev.mangareader.app

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.util.Log
import java.nio.ByteBuffer

/** Rust's software AV1 decoder (holo-av1), fed by [Av1FallbackPlayer]. */
object Av1Native {
    external fun open(width: Int, height: Int): Boolean
    external fun feed(buf: ByteBuffer, len: Int, ptsUs: Long): Int
    external fun drain(): Int
    external fun peekPts(timeoutMs: Int): Long
    external fun present(): Boolean
    external fun flush()
    external fun close()

    fun isAv1(mime: String?): Boolean =
        mime != null && (mime.equals("video/av01", true) || mime.equals("video/av1", true))
}

/**
 * Plays an AV1 video on phones whose chip can't: MediaExtractor reads packets, Rust's
 * rav1d decodes them, a present thread hands each frame to the GL thread on time, and
 * MediaCodec + AudioTrack play the sound. Ported from video-rs's Av1FallbackPlayer.
 * Works on MP4 / MKV addresses (MediaExtractor can't read HLS).
 */
class Av1FallbackPlayer(
    private val url: String,
    private val width: Int,
    private val height: Int,
    private val durationMs: Long,
    resumeMs: Long,
    private val onState: (playing: Boolean, buffering: Boolean, posMs: Long, durMs: Long, w: Int, h: Int) -> Unit,
    private val onCompleted: () -> Unit,
) {
    private val initialResumeMs = if (resumeMs > 1000 && (durationMs <= 0 || resumeMs < durationMs - 3000)) resumeMs else 0L

    @Volatile private var stopped = false
    @Volatile private var paused = false
    @Volatile private var decodeEof = false
    @Volatile private var speed = 1.0f
    /** Each seek bumps the generation; the video and audio threads each act on a new one. */
    @Volatile private var seekGen = 0
    @Volatile private var seekTargetUs = 0L
    @Volatile var currentPosMs = initialResumeMs
        private set

    private val pauseLock = Object()
    private var decodeThread: Thread? = null
    private var presentThread: Thread? = null
    private var audioThread: Thread? = null

    val isPlaying: Boolean get() = !stopped && !paused

    /** False when the decoder could not start. */
    fun start(): Boolean {
        if (!Av1Native.open(width, height)) return false
        onState(true, false, initialResumeMs, durationMs, width, height)
        decodeThread = Thread(::runVideoDecode, "av1-decode").apply { start() }
        presentThread = Thread(::runVideoPresent, "av1-present").apply { start() }
        audioThread = Thread(::runAudio, "av1-audio").apply { start() }
        return true
    }

    fun setPaused(p: Boolean) {
        paused = p
        synchronized(pauseLock) { pauseLock.notifyAll() }
        onState(!p, false, currentPosMs, durationMs, width, height)
    }

    fun seekTo(ms: Long) {
        seekTargetUs = ms.coerceAtLeast(0) * 1000L
        seekGen++
        currentPosMs = ms.coerceAtLeast(0)
        synchronized(pauseLock) { pauseLock.notifyAll() }
    }

    fun setSpeed(sp: Float) {
        speed = sp.coerceIn(0.25f, 4.0f)
    }

    fun stop() {
        stopped = true
        synchronized(pauseLock) { pauseLock.notifyAll() }
        Av1Native.close() // wakes a decode thread blocked on a full queue
        for (t in listOf(decodeThread, presentThread, audioThread)) {
            try { t?.join(400) } catch (_: InterruptedException) {}
        }
    }

    private fun waitWhilePaused() {
        synchronized(pauseLock) {
            try { pauseLock.wait(50) } catch (_: InterruptedException) {}
        }
    }

    private fun runVideoDecode() {
        val ex = MediaExtractor()
        try {
            ex.setDataSource(url)
            val vTrack = (0 until ex.trackCount).firstOrNull { Av1Native.isAv1(ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)) } ?: return
            ex.selectTrack(vTrack)
            if (initialResumeMs > 0) ex.seekTo(initialResumeMs * 1000L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            var buf = ByteBuffer.allocateDirect(2 * 1024 * 1024)
            var doneGen = seekGen
            while (!stopped) {
                if (seekGen != doneGen) {
                    doneGen = seekGen
                    Av1Native.flush()
                    ex.seekTo(seekTargetUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                    decodeEof = false
                }
                if (paused) {
                    waitWhilePaused()
                    continue
                }
                buf.clear()
                var size = try {
                    ex.readSampleData(buf, 0)
                } catch (_: IllegalArgumentException) {
                    buf = ByteBuffer.allocateDirect(buf.capacity() * 2)
                    ex.readSampleData(buf, 0)
                }
                if (size < 0) {
                    Av1Native.drain()
                    decodeEof = true
                    break
                }
                Av1Native.feed(buf, size, ex.sampleTime)
                ex.advance()
            }
        } catch (e: Exception) {
            Log.e(TAG, "AV1 decode failed", e)
        } finally {
            decodeEof = true
            try { ex.release() } catch (_: RuntimeException) {}
        }
    }

    private fun runVideoPresent() {
        var anchorSet = false
        var anchorWallNs = 0L
        var anchorPtsUs = 0L
        var anchorSpeed = speed
        var lastStateNs = 0L
        while (!stopped) {
            if (paused) {
                anchorSet = false
                waitWhilePaused()
                continue
            }
            val ptsUs = Av1Native.peekPts(30)
            if (ptsUs < 0) {
                if (decodeEof) {
                    onState(false, false, durationMs, durationMs, width, height)
                    onCompleted()
                    break
                }
                continue
            }
            val nowNs = System.nanoTime()
            if (!anchorSet || kotlin.math.abs(speed - anchorSpeed) > 0.01f) {
                anchorSet = true
                anchorWallNs = nowNs
                anchorPtsUs = ptsUs
                anchorSpeed = speed
            }
            val targetWallNs = anchorWallNs + ((ptsUs - anchorPtsUs) * 1000.0 / anchorSpeed).toLong()
            val waitNs = targetWallNs - nowNs
            if (waitNs > 1_500_000L) {
                val sleepMs = (waitNs - 500_000L) / 1_000_000L
                if (sleepMs > 200) {
                    // A seek jumped the clock: start timing again from this frame.
                    anchorWallNs = nowNs
                    anchorPtsUs = ptsUs
                } else {
                    try { Thread.sleep(sleepMs, ((waitNs - 500_000L) % 1_000_000L).toInt()) } catch (_: InterruptedException) {}
                }
            } else if (waitNs < -400_000_000L) {
                // Fell far behind (slow phone): carry on from here rather than racing.
                anchorWallNs = System.nanoTime()
                anchorPtsUs = ptsUs
            }
            if (Av1Native.present()) {
                currentPosMs = (ptsUs / 1000L).coerceAtLeast(0)
                val t = System.nanoTime()
                if (t - lastStateNs >= 500_000_000L) {
                    lastStateNs = t
                    onState(true, false, currentPosMs, durationMs, width, height)
                }
            }
        }
    }

    private fun runAudio() {
        val ex = MediaExtractor()
        var codec: MediaCodec? = null
        var track: AudioTrack? = null
        try {
            ex.setDataSource(url)
            val aTrack = (0 until ex.trackCount).firstOrNull { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true } ?: return
            val fmt = ex.getTrackFormat(aTrack)
            ex.selectTrack(aTrack)
            if (initialResumeMs > 0) ex.seekTo(initialResumeMs * 1000L, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
            val c = MediaCodec.createDecoderByType(fmt.getString(MediaFormat.KEY_MIME)!!)
            codec = c
            c.configure(fmt, null, null, 0)
            c.start()
            var sr = if (fmt.containsKey(MediaFormat.KEY_SAMPLE_RATE)) fmt.getInteger(MediaFormat.KEY_SAMPLE_RATE) else 48000
            var ch = if (fmt.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) fmt.getInteger(MediaFormat.KEY_CHANNEL_COUNT) else 2
            var t = makeAudioTrack(sr, ch).also { it.play() }
            track = t
            val info = MediaCodec.BufferInfo()
            var inEof = false
            var doneGen = seekGen
            while (!stopped) {
                if (seekGen != doneGen) {
                    doneGen = seekGen
                    ex.seekTo(seekTargetUs, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
                    c.flush()
                    t.pause(); t.flush()
                    inEof = false
                }
                if (paused) {
                    if (t.playState == AudioTrack.PLAYSTATE_PLAYING) t.pause()
                    waitWhilePaused()
                    continue
                }
                if (t.playState != AudioTrack.PLAYSTATE_PLAYING) t.play()
                if (!inEof) {
                    val inIdx = c.dequeueInputBuffer(5000)
                    if (inIdx >= 0) {
                        val inBuf = c.getInputBuffer(inIdx)!!
                        val sz = ex.readSampleData(inBuf, 0)
                        if (sz < 0) {
                            c.queueInputBuffer(inIdx, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inEof = true
                        } else {
                            c.queueInputBuffer(inIdx, 0, sz, ex.sampleTime, 0)
                            ex.advance()
                        }
                    }
                }
                val outIdx = c.dequeueOutputBuffer(info, 5000)
                if (outIdx >= 0) {
                    val outBuf = c.getOutputBuffer(outIdx)
                    if (outBuf != null && info.size > 0) {
                        outBuf.position(info.offset)
                        outBuf.limit(info.offset + info.size)
                        t.write(outBuf, info.size, AudioTrack.WRITE_BLOCKING)
                    }
                    c.releaseOutputBuffer(outIdx, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
                } else if (outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    val of = c.outputFormat
                    val nsr = if (of.containsKey(MediaFormat.KEY_SAMPLE_RATE)) of.getInteger(MediaFormat.KEY_SAMPLE_RATE) else sr
                    val nch = if (of.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) of.getInteger(MediaFormat.KEY_CHANNEL_COUNT) else ch
                    if (nsr != sr || nch != ch) {
                        sr = nsr
                        ch = nch
                        try { t.stop(); t.release() } catch (_: RuntimeException) {}
                        t = makeAudioTrack(sr, ch).also { it.play() }
                        track = t
                    }
                }
            }
        } catch (e: Exception) {
            Log.e(TAG, "AV1 audio failed", e)
        } finally {
            track?.let { try { it.stop(); it.release() } catch (_: RuntimeException) {} }
            codec?.let { try { it.stop(); it.release() } catch (_: RuntimeException) {} }
            try { ex.release() } catch (_: RuntimeException) {}
        }
    }

    private fun makeAudioTrack(sr: Int, ch: Int): AudioTrack {
        val mask = if (ch == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
        val minBuf = AudioTrack.getMinBufferSize(sr, mask, AudioFormat.ENCODING_PCM_16BIT)
        return AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
            .setAudioFormat(AudioFormat.Builder().setSampleRate(sr).setChannelMask(mask).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build())
            .setBufferSizeInBytes(maxOf(minBuf * 2, 16384))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
    }

    companion object {
        private const val TAG = "HoloAv1"
    }
}
