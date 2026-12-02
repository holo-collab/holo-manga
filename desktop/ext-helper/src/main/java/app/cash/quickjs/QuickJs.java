package app.cash.quickjs;

import java.io.Closeable;
import java.util.concurrent.atomic.AtomicLong;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Mihon gives extensions the QuickJS engine. Here the desktop app runs QuickJS and this
 * sends it the scripts: one engine per instance, keeping what its scripts define until
 * closed. Values come back as QuickJS gives them: String, Integer, Double, Boolean,
 * Object[] or null.
 */
public final class QuickJs implements Closeable {
    private static final AtomicLong NEXT = new AtomicLong(1);
    private static final long LIMIT_MS = 60_000;
    private final long engine = NEXT.getAndIncrement();
    private boolean closed;

    private QuickJs() {}

    public static QuickJs create() { return new QuickJs(); }

    public Object evaluate(String script) { return evaluate(script, "?"); }

    public synchronized Object evaluate(String script, String fileName) {
        if (closed) throw new IllegalStateException("QuickJs instance was closed");
        JSONObject answer = holo.Host.ask("js", new JSONObject().put("op", "eval").put("engine", engine).put("script", script), LIMIT_MS);
        String err = answer.optString("err");
        if (!err.isEmpty()) throw new QuickJsException(err);
        return decode(answer.opt("value"));
    }

    /** The app's JSON for a value (fractions marked as {"f": n}) as the Java value QuickJS gives. */
    public static Object decode(Object v) {
        if (v == null || v == JSONObject.NULL) return null;
        if (v instanceof Number) return ((Number) v).intValue();
        if (v instanceof JSONObject) return ((JSONObject) v).optDouble("f");
        if (v instanceof JSONArray) {
            JSONArray a = (JSONArray) v;
            Object[] out = new Object[a.length()];
            for (int i = 0; i < out.length; i++) out[i] = decode(a.opt(i));
            return out;
        }
        return v;
    }

    @Override public synchronized void close() {
        if (closed) return;
        closed = true;
        holo.Host.ask("js", new JSONObject().put("op", "close").put("engine", engine), LIMIT_MS);
    }
}
