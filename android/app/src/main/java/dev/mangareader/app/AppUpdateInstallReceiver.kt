package dev.mangareader.app

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import java.io.File

/**
 * Receives [PackageInstaller.Session] completion/prompt callbacks and
 * [Intent.ACTION_MY_PACKAGE_REPLACED] so in-app self-updates report exact status,
 * clean up staged APKs, and automatically relaunch Holo Manga once updated.
 */
class AppUpdateInstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        when (action) {
            AppUpdater.ACTION_INSTALL_RESULT -> handleInstallResult(context, intent)
            Intent.ACTION_MY_PACKAGE_REPLACED -> handlePackageReplaced(context)
        }
    }

    private fun handleInstallResult(context: Context, intent: Intent) {
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val apkPath = intent.getStringExtra(AppUpdater.EXTRA_APK_PATH)

        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val confirmIntent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                } else {
                    intent.getParcelableExtra(Intent.EXTRA_INTENT)
                }
                if (confirmIntent != null) {
                    confirmIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    try {
                        context.startActivity(confirmIntent)
                    } catch (e: Exception) {
                        AppUpdater.clearPendingRelaunch(context)
                        MainActivity.deliverAppUpdateInstallError("Couldn't open install confirmation: ${e.message ?: e.javaClass.simpleName}")
                    }
                } else {
                    AppUpdater.clearPendingRelaunch(context)
                    MainActivity.deliverAppUpdateInstallError("System did not provide install confirmation")
                }
            }
            PackageInstaller.STATUS_SUCCESS -> {
                if (!apkPath.isNullOrEmpty()) {
                    try { File(apkPath).delete() } catch (_: Exception) {}
                }
                AppUpdater.cleanupAll(context.cacheDir)
                MainActivity.deliverAppUpdateInstallDone("Update installed")
                relaunchApp(context)
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> {
                AppUpdater.clearPendingRelaunch(context)
                MainActivity.deliverAppUpdateInstallCancelled()
            }
            else -> {
                AppUpdater.clearPendingRelaunch(context)
                val rawMsg = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
                MainActivity.deliverAppUpdateInstallError(AppUpdater.failureMessageForStatus(status, rawMsg))
            }
        }
    }

    private fun handlePackageReplaced(context: Context) {
        AppUpdater.cleanupAll(context.cacheDir)
        if (!AppUpdater.consumePendingRelaunch(context)) {
            return
        }
        relaunchApp(context)
    }

    private fun relaunchApp(context: Context) {
        val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?: Intent(context, MainActivity::class.java)
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        try {
            context.startActivity(launch)
        } catch (_: Exception) {
            // Android 10+ may restrict background activity launches if the screen is locked;
            // the updated app will still open cleanly on next tap.
        }
    }
}
