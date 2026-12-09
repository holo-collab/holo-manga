package android.webkit;

import java.util.Collections;
import java.util.Map;

/**
 * A browser window. There is none in the helper: each page load is passed to the
 * desktop app, which opens it in a real browser engine, copies the cookies it ends
 * with into [CookieManager] and reports back; then the extension's client hears
 * that the page finished, as on a phone.
 */
public class WebView extends android.view.View {
    private final WebSettings settings = new WebSettings();
    private WebViewClient client = new WebViewClient();
    private volatile boolean destroyed;
    private String url;

    public WebView(android.content.Context c) {}
    public WebSettings getSettings() { return settings; }
    public void setWebViewClient(WebViewClient c) { client = c; }
    public WebViewClient getWebViewClient() { return client; }
    public void setWebChromeClient(WebChromeClient c) {}
    public void addJavascriptInterface(Object o, String name) {}
    public void loadUrl(String url) { loadUrl(url, Collections.emptyMap()); }
    public void loadUrl(String url, Map<String, String> headers) {
        this.url = url;
        holo.Host.openPage(url, headers, settings.getUserAgentString(), finalUrl -> {
            if (!destroyed) new android.os.Handler().post(() -> client.onPageFinished(this, finalUrl));
        });
    }
    public void loadDataWithBaseURL(String base, String data, String mime, String enc, String history) {}
    public void evaluateJavascript(String script, ValueCallback<String> done) {
        holo.Host.runScript(script, result -> { if (done != null) new android.os.Handler().post(() -> done.onReceiveValue(result)); });
    }
    public String getUrl() { return url; }
    /** There is no page title in the helper; only the phone reads it, and only for a hidden check page. */
    public String getTitle() { return null; }
    public void stopLoading() {}
    public void destroy() { destroyed = true; }
    public void clearCache(boolean all) {}
}
