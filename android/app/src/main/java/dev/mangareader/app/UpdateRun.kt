package dev.mangareader.app

/**
 * Keeps track of one library update so the app can hold a foreground service for exactly as long
 * as the update runs: started with the first progress, ended with the result, the Stop button,
 * the app being swept away, or Android's time limit for this kind of service.
 * Pure logic: the caller does what the returned [Step] says.
 */
class UpdateRun {
    enum class Step { NONE, START_SERVICE, STOP_SERVICE, STOP_ENGINE, STOP_ENGINE_AND_SERVICE }

    @Volatile var active = false
        private set

    /** One more title answered (or the first call, with nothing done yet). */
    @Synchronized fun progress(done: Int, total: Int): Step {
        if (active || total <= 0 || done >= total) return Step.NONE
        active = true
        return Step.START_SERVICE
    }

    /** The engine reported the result (also after a Stop). */
    @Synchronized fun finished(): Step {
        if (!active) return Step.NONE
        active = false
        return Step.STOP_SERVICE
    }

    /** The notification's Stop button: the engine stops and answers with a result, which ends the service. */
    @Synchronized fun stopTapped(): Step = if (active) Step.STOP_ENGINE else Step.NONE

    /** The app was swept away from recents: nothing may keep running or keep a notification. */
    @Synchronized fun taskRemoved(): Step {
        if (!active) return Step.NONE
        active = false
        return Step.STOP_ENGINE_AND_SERVICE
    }

    /** Android's time limit for a data-sync service ran out. */
    @Synchronized fun timeout(): Step = taskRemoved()

    /** The window is destroyed (Back, a rotation, memory): the update's threads must go on. */
    fun keepWorkersAfterWindowCloses(): Boolean = active

    /** A service that starts after the update already ended has nothing to do. */
    fun serviceShouldStay(): Boolean = active

    companion object {
        /**
         * Starts the foreground service the way the caller says; false when Android refuses (an app in
         * the background may not start one since Android 12). A refusal is never an error: the update
         * goes on inside whatever keeps the app running (the window, or the scheduled job).
         */
        fun tryStart(start: () -> Unit): Boolean = try {
            start()
            true
        } catch (_: Throwable) {
            false
        }
    }
}
