package dev.mangareader.app

/** The strip along each side edge that Android keeps for its own Back gesture. */
object PlayerGestures {
    /**
     * The left and right strip widths in pixels, from what the system reports. A drag that
     * starts inside one belongs to the system (Back), so the app seeks, turns and scrolls
     * nothing for it. Never negative, never more than a third of the screen each.
     */
    fun edgeStrips(left: Int, right: Int, widthPx: Int): IntArray {
        val cap = (widthPx / 3).coerceAtLeast(0)
        return intArrayOf(left.coerceIn(0, cap), right.coerceIn(0, cap))
    }
}
