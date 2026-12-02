package android.webkit;

import holo.CookieStore;

import java.io.File;

/** The cookie store shared by extensions and the app's browser window, kept between runs. */
public class CookieManager {
    private static CookieManager instance;
    private final CookieStore store;

    private CookieManager(CookieStore store) { this.store = store; }

    public static synchronized CookieManager getInstance() {
        if (instance == null) instance = new CookieManager(new CookieStore(new File(android.content.Context.dataDir(), "cookies.json")));
        return instance;
    }

    public void setCookie(String url, String value) { store.set(url, value); }
    public void setCookie(String url, String value, ValueCallback<Boolean> done) {
        store.set(url, value);
        if (done != null) done.onReceiveValue(true);
    }
    public String getCookie(String url) { return store.get(url); }
    public void removeAllCookies(ValueCallback<Boolean> done) {
        store.clear(false);
        if (done != null) done.onReceiveValue(true);
    }
    public void removeSessionCookies(ValueCallback<Boolean> done) {
        store.clear(true);
        if (done != null) done.onReceiveValue(true);
    }
    public boolean hasCookies() { return !store.isEmpty(); }
    public void flush() {}
    public void setAcceptCookie(boolean accept) {}
    public void setAcceptThirdPartyCookies(WebView view, boolean accept) {}
}
