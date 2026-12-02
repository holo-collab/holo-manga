package android.webkit;
import java.io.InputStream;
import java.util.Map;
public class WebResourceResponse {
    private String mime, encoding, reason;
    private int status = 200;
    private Map<String, String> headers;
    private InputStream data;
    public WebResourceResponse(String mime, String encoding, InputStream data) { this.mime = mime; this.encoding = encoding; this.data = data; }
    public WebResourceResponse(String mime, String encoding, int status, String reason, Map<String, String> headers, InputStream data) {
        this(mime, encoding, data); this.status = status; this.reason = reason; this.headers = headers;
    }
    public int getStatusCode() { return status; }
    public String getReasonPhrase() { return reason; }
    public String getMimeType() { return mime; }
    public String getEncoding() { return encoding; }
    public Map<String, String> getResponseHeaders() { return headers; }
    public InputStream getData() { return data; }
}
