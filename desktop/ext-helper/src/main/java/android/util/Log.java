package android.util;

/** Extension log lines go to the helper's error stream, which the Rust side shows. */
public final class Log {
    private static int out(String level, String tag, String msg, Throwable t) {
        System.err.println(level + "/" + tag + ": " + msg + (t != null ? " (" + t + ")" : ""));
        return 0;
    }
    public static int v(String tag, String msg) { return out("V", tag, msg, null); }
    public static int v(String tag, String msg, Throwable t) { return out("V", tag, msg, t); }
    public static int d(String tag, String msg) { return out("D", tag, msg, null); }
    public static int d(String tag, String msg, Throwable t) { return out("D", tag, msg, t); }
    public static int i(String tag, String msg) { return out("I", tag, msg, null); }
    public static int i(String tag, String msg, Throwable t) { return out("I", tag, msg, t); }
    public static int w(String tag, String msg) { return out("W", tag, msg, null); }
    public static int w(String tag, String msg, Throwable t) { return out("W", tag, msg, t); }
    public static int w(String tag, Throwable t) { return out("W", tag, "", t); }
    public static int e(String tag, String msg) { return out("E", tag, msg, null); }
    public static int e(String tag, String msg, Throwable t) { return out("E", tag, msg, t); }
    public static int wtf(String tag, String msg) { return out("F", tag, msg, null); }
    public static int wtf(String tag, String msg, Throwable t) { return out("F", tag, msg, t); }
    public static String getStackTraceString(Throwable t) { return t == null ? "" : t.toString(); }
}
