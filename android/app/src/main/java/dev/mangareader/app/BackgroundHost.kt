package dev.mangareader.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/**
 * Stands in for the app's window while an automatic update runs with the app closed:
 * it loads the extensions, answers the engine's chapter requests and posts the usual
 * update notifications. The engine sends it nothing else.
 */
class BackgroundHost(private val ctx: Context) {
    private val ext = ExtensionHost(ctx)
    private val notifier = LibraryUpdateNotifier(ctx)
    private val main = Handler(Looper.getMainLooper())
    private val lanes = ConcurrentHashMap<Long, ThreadPoolExecutor>()

    fun start() {
        Thread {
            nativeStartBackground(this, ctx.filesDir.absolutePath)
            nativeSourcesLoaded(ext.reloadExtensions())
            AutoUpdate.nativeAutoUpdateNow()
        }.start()
    }

    /** A tracking job with the app closed: the engine without its window, then the tracking worker. */
    fun startForTracking() {
        TrackerGate.ext = ext
        Thread {
            nativeStartBackground(this, ctx.filesDir.absolutePath)
            TrackingJob.nativeTrackingNow()
        }.start()
    }

    // One lane per site, as in the app, so each site's own speed limit holds.
    private fun lane(sourceId: Long) = lanes.computeIfAbsent(sourceId) {
        ThreadPoolExecutor(
            ExtensionHost.UPDATES_PER_SOURCE, ExtensionHost.UPDATES_PER_SOURCE,
            30L, TimeUnit.SECONDS, LinkedBlockingQueue(),
        ).apply { allowCoreThreadTimeOut(true) }
    }

    fun onFetchChapters(sourceId: Long, mangaUrl: String, mangaTitle: String, background: Boolean) {
        val ticket = ext.updateTicket()
        lane(sourceId).execute {
            val (json, err) = ext.fetchChapters(sourceId, mangaUrl, mangaTitle, ticket, background)
            nativeChaptersLoaded(sourceId, mangaUrl, json, err)
        }
    }

    fun onLibraryUpdateProgress(done: Int, total: Int, title: String, anime: Boolean) {
        main.post {
            notifier.progress(done, total, title, anime)
            // Tried here too: Android may refuse a service start from a job; then the job's own time is all there is.
            if (UpdateService.run.progress(done, total) == UpdateRun.Step.START_SERVICE) {
                UpdateService.stopEngine = { nativeStopLibraryCheck() }
                UpdateService.start(ctx)
            }
        }
    }

    fun onLibraryUpdateDone(newChapters: Int, updatedManga: Int, failed: Int, titles: String, anime: Boolean, noConnection: Boolean, unreached: Int, total: Int, stopped: Boolean, checked: Int) {
        // A library update that woke the Torrentio add-on lets it go again, unless the app is open and may be using it.
        if (!MainActivity.live) TorrentioAddon.stop()
        main.post {
            if (UpdateService.run.finished() == UpdateRun.Step.STOP_SERVICE) UpdateService.stop(ctx)
            notifier.done(newChapters, updatedManga, failed, titles, anime, noConnection, unreached, total, stopped, checked)
        }
    }

    fun onAutoUpdateFinished(retry: Boolean) = AutoUpdate.finished(retry)

    fun onSetSecureDns(mode: Int, provider: Int) = SecureDns.set(SecureDnsMode.of(mode), SecureDnsProvider.of(provider))

    fun onStopLibraryFetch() = ext.stopUpdates()

    fun onScheduleTrackingJob(on: Boolean) = TrackingJob.schedule(ctx, on)

    fun onTrackingIdle(retry: Boolean) = TrackingJob.idle(retry)

    fun onScheduleAutoUpdate(hours: Int, wifiOnly: Boolean, charging: Boolean) =
        AutoUpdate.schedule(ctx, hours, wifiOnly, charging)

    private external fun nativeStartBackground(host: BackgroundHost, dataDir: String)
    private external fun nativeStopLibraryCheck()
    private external fun nativeSourcesLoaded(json: String)
    private external fun nativeChaptersLoaded(sourceId: Long, mangaUrl: String, json: String, error: String)

    companion object {
        init {
            System.loadLibrary("mangareader")
        }
    }
}
