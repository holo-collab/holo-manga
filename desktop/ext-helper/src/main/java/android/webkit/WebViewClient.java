package android.webkit;
public class WebViewClient {
    public void onPageStarted(WebView view, String url, android.graphics.Bitmap favicon) {}
    public void onPageFinished(WebView view, String url) {}
    public boolean shouldOverrideUrlLoading(WebView view, String url) { return false; }
    public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) { return false; }
    public WebResourceResponse shouldInterceptRequest(WebView view, String url) { return null; }
    public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) { return null; }
    public void onLoadResource(WebView view, String url) {}
    public void onReceivedError(WebView view, int code, String description, String url) {}
    public void onReceivedHttpError(WebView view, WebResourceRequest request, WebResourceResponse response) {}
}
