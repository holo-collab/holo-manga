package android.widget;

/** A short message for the person; the helper passes it to the app to show. */
public class Toast {
    public static final int LENGTH_SHORT = 0, LENGTH_LONG = 1;
    private final CharSequence text;
    private Toast(CharSequence t) { text = t; }
    public static Toast makeText(android.content.Context c, CharSequence text, int duration) { return new Toast(text); }
    public static Toast makeText(android.content.Context c, int resId, int duration) { return new Toast(""); }
    public void show() { holo.Host.notice(String.valueOf(text)); }
}
