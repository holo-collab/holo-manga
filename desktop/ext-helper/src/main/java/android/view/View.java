package android.view;

/** Settings boxes extensions poke at while typing; on desktop they are drawn by the app. */
public class View {
    private boolean enabled = true;
    public View findViewById(int id) { return null; }
    public View getRootView() { return this; }
    public void setEnabled(boolean e) { enabled = e; }
    public boolean isEnabled() { return enabled; }
    public android.content.Context getContext() { return holo.Host.APP; }
    public boolean post(Runnable r) { return new android.os.Handler().post(r); }
    public boolean postDelayed(Runnable r, long ms) { return new android.os.Handler().postDelayed(r, ms); }
}
