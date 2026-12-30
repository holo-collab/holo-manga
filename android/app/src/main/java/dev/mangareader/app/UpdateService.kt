package dev.mangareader.app

import android.app.Notification
import android.app.NotificationManager
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log

/**
 * Handles the library update notification's Stop button without starting or referencing [UpdateService],
 * so stopping both foreground updates and background JobScheduler updates works cleanly on Android 12–16+.
 */
class UpdateStopReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_STOP) return
        val step = run.stopTapped()
        val stopper = stopEngine
        if (step == UpdateRun.Step.STOP_ENGINE || !serviceRunning) {
            if (stopper != null) {
                stopper.invoke()
            } else {
                // Stale progress notification with no active run: dismiss it cleanly.
                (context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager)
                    ?.cancel(LibraryUpdateNotifier.ID_PROGRESS)
            }
        }
    }

    companion object {
        const val ACTION_STOP = "dev.mangareader.app.STOP_UPDATE"

        /** The one foreground-service update run in this process. */
        val run = UpdateRun()

        /** What ends the engine's check (set by whoever hosts the engine: MainActivity or BackgroundHost). */
        @Volatile var stopEngine: (() -> Unit)? = null
        @Volatile internal var foregroundStarted = false
        @Volatile internal var serviceRunning = false

        /** True while UpdateService currently holds the progress notification. */
        fun holdsNotification(): Boolean = foregroundStarted
    }
}

/**
 * Keeps the app alive while a user-initiated foreground library update runs. Without it Android treats the app as idle as soon
 * as it leaves the screen: the network is cut while the screen is off and the process can be frozen,
 * so the count stops until the app is opened again. The update's own notification is this service's
 * notification, so the user sees it counting and can stop it from there.
 */
class UpdateService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        pendingStart = false
        when (intent?.action) {
            UpdateStopReceiver.ACTION_STOP -> {
                if (UpdateStopReceiver.run.stopTapped() == UpdateRun.Step.STOP_ENGINE) {
                    UpdateStopReceiver.stopEngine?.invoke()
                }
                if (!UpdateStopReceiver.foregroundStarted) stopSelf()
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
            UpdateStopReceiver.foregroundStarted = true
        } catch (t: Throwable) {
            Log.w(TAG, "could not go to the foreground", t)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!UpdateStopReceiver.serviceRunning || !UpdateStopReceiver.run.serviceShouldStay()) stopSelf()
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
        if (UpdateStopReceiver.run.taskRemoved() == UpdateRun.Step.STOP_ENGINE_AND_SERVICE) {
            UpdateStopReceiver.stopEngine?.invoke()
        }
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        UpdateStopReceiver.foregroundStarted = false
        pendingStart = false
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "UpdateService"
        @Volatile private var pendingStart = false

        fun start(ctx: Context) {
            UpdateStopReceiver.serviceRunning = true
            pendingStart = true
            val ok = UpdateRun.tryStart {
                val i = Intent(ctx, UpdateService::class.java)
                if (Build.VERSION.SDK_INT >= 26) ctx.startForegroundService(i) else ctx.startService(i)
            }
            if (!ok) {
                UpdateStopReceiver.serviceRunning = false
                pendingStart = false
            }
            Log.i(TAG, if (ok) "service start requested" else "service start refused, the update runs without it")
        }

        fun stop(ctx: Context) {
            UpdateStopReceiver.serviceRunning = false
            // On Android 12+, calling stopService() before onStartCommand() runs cancels the
            // pending startForegroundService() before startForeground() is called, triggering
            // ForegroundServiceDidNotStartInTimeException. Let onStartCommand() call startForeground()
            // and stopSelf() cleanly when a start is still in flight.
            if (UpdateStopReceiver.foregroundStarted || !pendingStart) {
                ctx.stopService(Intent(ctx, UpdateService::class.java))
            }
        }
    }
}
