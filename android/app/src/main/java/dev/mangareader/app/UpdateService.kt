package dev.mangareader.app

import android.app.Notification
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

/**
 * Keeps the app alive while a library update runs. Without it Android treats the app as idle as soon
 * as it leaves the screen: the network is cut while the screen is off and the process can be frozen,
 * so the count stops until the app is opened again. The update's own notification is this service's
 * notification, so the user sees it counting and can stop it from there.
 */
class UpdateService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        pendingStart = false
        when (intent?.action) {
            ACTION_STOP -> {
                // The notification's Stop button: the engine ends the check and answers with its result.
                if (UpdateService.run.stopTapped() == UpdateRun.Step.STOP_ENGINE) stopEngine?.invoke()
                if (!foregroundStarted) stopSelf()
                return START_NOT_STICKY
            }
        }
        val n = LibraryUpdateNotifier(this).foregroundNotification()
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(LibraryUpdateNotifier.ID_PROGRESS, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(LibraryUpdateNotifier.ID_PROGRESS, n)
            }
            foregroundStarted = true
        } catch (t: Throwable) {
            Log.w(TAG, "could not go to the foreground", t)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!running || !run.serviceShouldStay()) stopSelf()
        return START_NOT_STICKY
    }

    /** Android 15: a data-sync service may only run about six hours a day. End cleanly. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "time limit reached")
        endEverything()
    }

    /** The app was swept away from recents mid-update. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        endEverything()
    }

    private fun endEverything() {
        if (run.taskRemoved() == UpdateRun.Step.STOP_ENGINE_AND_SERVICE) stopEngine?.invoke()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        foregroundStarted = false
        pendingStart = false
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "UpdateService"
        const val ACTION_STOP = "dev.mangareader.app.STOP_UPDATE"

        /** The one update in this process. */
        val run = UpdateRun()

        /** What ends the engine's check (set by whoever hosts the engine: the window or the background host). */
        @Volatile var stopEngine: (() -> Unit)? = null
        @Volatile private var foregroundStarted = false
        @Volatile private var pendingStart = false
        @Volatile var running = false
            private set

        /** True while the service holds the progress notification. */
        fun holdsNotification(): Boolean = foregroundStarted

        fun start(ctx: Context) {
            running = true
            pendingStart = true
            val ok = UpdateRun.tryStart {
                val i = Intent(ctx, UpdateService::class.java)
                if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(i) else ctx.startService(i)
            }
            if (!ok) {
                running = false
                pendingStart = false
            }
            // Not allowed from where the app is now: the update goes on as before, inside its window or job.
            Log.i(TAG, if (ok) "service start requested" else "service start refused, the update runs without it")
        }

        fun stop(ctx: Context) {
            running = false
            // On Android 12+, calling stopService() before onStartCommand() runs cancels the
            // pending startForegroundService() before startForeground() is called, triggering
            // ForegroundServiceDidNotStartInTimeException. Let onStartCommand() call startForeground()
            // and stopSelf() cleanly when a start is still in flight.
            if (foregroundStarted || !pendingStart) {
                ctx.stopService(Intent(ctx, UpdateService::class.java))
            }
        }
    }
}
