package android.content;
public class ContextWrapper extends Context {
    public ContextWrapper() {}
    public ContextWrapper(Context base) {}
    public Context getBaseContext() { return this; }
}
