package android.webkit;
public class WebSettings {
    public static final int LOAD_DEFAULT = -1, LOAD_NO_CACHE = 2;
    private boolean js, dom, images = true;
    private String ua = eu.kanade.tachiyomi.network.NetworkHelperKt.DEFAULT_USER_AGENT;
    public void setJavaScriptEnabled(boolean v) { js = v; }
    public boolean getJavaScriptEnabled() { return js; }
    public void setDomStorageEnabled(boolean v) { dom = v; }
    public boolean getDomStorageEnabled() { return dom; }
    public void setDatabaseEnabled(boolean v) {}
    public void setLoadsImagesAutomatically(boolean v) { images = v; }
    public void setBlockNetworkImage(boolean v) { images = !v; }
    public void setCacheMode(int m) {}
    public void setUserAgentString(String v) { if (v != null && !v.isEmpty()) ua = v; }
    public String getUserAgentString() { return ua; }
    public static String getDefaultUserAgent(android.content.Context c) { return eu.kanade.tachiyomi.network.NetworkHelperKt.DEFAULT_USER_AGENT; }
}
