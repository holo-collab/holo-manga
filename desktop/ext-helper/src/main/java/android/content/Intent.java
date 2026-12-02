package android.content;

import android.net.Uri;

public class Intent {
    private String action;
    private Uri data;
    public Intent() {}
    public Intent(String action) { this.action = action; }
    public Intent setAction(String action) { this.action = action; return this; }
    public String getAction() { return action; }
    public Uri getData() { return data; }
    public Intent setData(Uri data) { this.data = data; return this; }
    public Intent putExtra(String key, String value) { return this; }
    public Intent setFlags(int flags) { return this; }
    public Intent addFlags(int flags) { return this; }
}
