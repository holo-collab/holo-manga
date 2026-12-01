package dev.mangareader.app

/** Where the player keeps swipes for itself instead of letting Android's Back gesture take them. */
object PlayerGestures {
    /** Android honours at most this much of each side edge. */
    private const val MAX_DP = 200f

    /**
     * The bottom strip, across the whole width, as left/top/right/bottom pixels. It holds the
     * seek bar and the episode buttons, where a drag often starts right at the edge.
     */
    fun backExclusion(width: Int, height: Int, density: Float): IntArray {
        val strip = (MAX_DP * density).toInt().coerceAtMost(height)
        return intArrayOf(0, height - strip, width, height)
    }
}
