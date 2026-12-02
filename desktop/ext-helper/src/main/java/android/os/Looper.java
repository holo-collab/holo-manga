package android.os;

import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;

/** One "main" thread, as on a phone, that runs posted jobs in order. */
public final class Looper {
    private static final Looper MAIN = new Looper();
    final ScheduledExecutorService thread = Executors.newSingleThreadScheduledExecutor(r -> {
        Thread t = new Thread(r, "main");
        t.setDaemon(true);
        MAIN_THREAD[0] = t;
        return t;
    });
    private static final Thread[] MAIN_THREAD = new Thread[1];
    private Looper() {}
    public static Looper getMainLooper() { return MAIN; }
    public static Looper myLooper() { return Thread.currentThread() == MAIN_THREAD[0] ? MAIN : null; }
    public Thread getThread() { return MAIN_THREAD[0]; }
}
