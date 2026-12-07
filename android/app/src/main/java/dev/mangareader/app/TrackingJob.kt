package dev.mangareader.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log

/**
 * Sends the updates that wait for a list site when the phone has a network, with the app open
 * or closed. The job exists only while updates wait (core says when); it runs the engine's
 * tracking worker, in the open app's engine or in a window-less [BackgroundHost], and ends when
 * the worker has nothing left to do now or after ten minutes.
 */
object TrackingJob {
    private const val TAG = "TrackingJob"
    const val JOB_ID = 4120
    const val RUN_LIMIT_MS = 10 * 60 * 1000L

    /** What the job needs: any network, and it survives a restart of the phone. */
    data class Plan(val id: Int, val networkType: Int, val persisted: Boolean)

    fun plan(on: Boolean): Plan? = if (on) Plan(JOB_ID, JobInfo.NETWORK_TYPE_ANY, true) else null

    /** Ask Android to come back when the worker went quiet with updates still waiting. */
    fun retryWanted(waiting: Boolean): Boolean = waiting

    /** Out of time: something was still going, so ask again. */
    fun retryAfterTimeout(): Boolean = true

    @Volatile private var running: Pair<JobService, JobParameters>? = null
    @Volatile private var host: BackgroundHost? = null
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private var giveUp: Runnable? = null

    fun schedule(ctx: Context, on: Boolean) {
        val js = ctx.getSystemService(JobScheduler::class.java) ?: return
        val plan = plan(on)
        if (plan == null) {
            js.cancel(JOB_ID)
            return
        }
        // One waiting job is enough; scheduling again would only restart it.
        if (js.getPendingJob(JOB_ID) != null) return
        val job = JobInfo.Builder(plan.id, ComponentName(ctx, TrackingJobService::class.java))
            .setRequiredNetworkType(plan.networkType)
            .setPersisted(plan.persisted)
            .build()
        val ok = runCatching { js.schedule(job) == JobScheduler.RESULT_SUCCESS }.getOrDefault(false)
        Log.i(TAG, "scheduled=$ok")
    }

    /** Android's job came due. */
    fun start(job: JobService, params: JobParameters) {
        running = job to params
        val stop = Runnable { finished(retryAfterTimeout()) }
        giveUp = stop
        main.postDelayed(stop, RUN_LIMIT_MS)
        if (MainActivity.live) {
            // The app is open: its engine is running.
            nativeTrackingNow()
        } else {
            val h = host ?: BackgroundHost(job.applicationContext).also { host = it }
            h.startForTracking()
        }
    }

    /** The worker has nothing left to do now: Android may let the phone sleep again. */
    fun idle(waiting: Boolean) = finished(retryWanted(waiting))

    private fun finished(retry: Boolean) {
        val (job, params) = running ?: return
        running = null
        giveUp?.let { main.removeCallbacks(it) }
        giveUp = null
        Log.i(TAG, "finished retry=$retry")
        job.jobFinished(params, retry)
    }

    /** Android ended the job early; it tries again later. */
    fun stopped() {
        running = null
        giveUp?.let { main.removeCallbacks(it) }
        giveUp = null
    }

    /** Pokes the worker in the running engine (a no-op there while nobody is signed in). */
    @JvmStatic external fun nativeTrackingNow()
}

class TrackingJobService : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        TrackingJob.start(this, params)
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        TrackingJob.stopped()
        return true
    }
}
