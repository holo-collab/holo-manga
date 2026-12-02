package android.os;

import java.util.concurrent.TimeUnit;

public class Handler {
    private final Looper looper;
    public Handler() { this(Looper.getMainLooper()); }
    public Handler(Looper looper) { this.looper = looper; }
    public final boolean post(Runnable r) { looper.thread.execute(r); return true; }
    public final boolean postDelayed(Runnable r, long ms) { looper.thread.schedule(r, ms, TimeUnit.MILLISECONDS); return true; }
    public final void removeCallbacksAndMessages(Object token) {}
    public final Looper getLooper() { return looper; }
}
