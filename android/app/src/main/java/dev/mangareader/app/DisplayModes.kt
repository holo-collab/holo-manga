package dev.mangareader.app

/** One way the screen can run: its picture size and how often it refreshes. */
data class ScreenMode(val id: Int, val width: Int, val height: Int, val hz: Float)

object DisplayModes {
    /**
     * The mode the app should ask for: the fastest one at the size the screen runs now. A mode at
     * another size is never picked (switching size flashes the screen), and the one running
     * now wins a tie, so nothing changes when it is already the fastest. Folded and unfolded
     * screens have their own lists; the caller passes the one for the screen it is on.
     */
    fun fastest(current: ScreenMode, all: List<ScreenMode>): ScreenMode {
        var best = current
        for (m in all) {
            if (m.width != current.width || m.height != current.height) continue
            if (m.hz > best.hz + 0.5f) best = m
        }
        return best
    }

    /**
     * Picks the lowest exact integer multiple (1x..4x) of [fps] present in [supportedRates]
     * so 23.976/24 fps anime selects 24 Hz when available, or 48 Hz (2x24) on LTPO panels
     * that omit 24 Hz from their divider table (e.g. OPPO Find X9 Ultra).
     * Returns [fps] unchanged when [supportedRates] is empty, or 0f when [fps] <= 1f.
     */
    fun videoRefreshRate(fps: Float, supportedRates: List<Float>): Float {
        if (fps <= 1f) return 0f
        if (supportedRates.isEmpty()) return fps
        val sorted = supportedRates.filter { it >= 23.5f }.sorted()
        if (sorted.isEmpty()) return fps
        for (mult in 1..4) {
            val target = fps * mult
            val tol = 0.6f * mult
            val match = sorted.firstOrNull { kotlin.math.abs(it - target) <= tol }
            if (match != null) return match
        }
        return sorted.firstOrNull { it >= fps - 0.5f } ?: fps
    }
}
