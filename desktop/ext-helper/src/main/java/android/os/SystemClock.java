package android.os;
public final class SystemClock {
    private static final long START = System.nanoTime();
    public static long elapsedRealtime() { return (System.nanoTime() - START) / 1_000_000L + 1_000_000L; }
    public static long uptimeMillis() { return elapsedRealtime(); }
    public static void sleep(long ms) { try { Thread.sleep(ms); } catch (InterruptedException ignored) {} }
}
