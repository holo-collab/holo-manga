package androidx.preference;

import android.content.Context;
import android.content.SharedPreferences;
import org.json.JSONObject;

/**
 * One setting an extension asks for. Nothing is drawn here: the screen is sent to
 * the desktop app as a list, and changes come back through [PreferenceScreen].
 */
public class Preference {
    public interface OnPreferenceChangeListener { boolean onPreferenceChange(Preference preference, Object newValue); }
    public interface OnPreferenceClickListener { boolean onPreferenceClick(Preference preference); }

    private final Context context;
    private String key;
    private CharSequence title, summary;
    private Object defaultValue;
    private boolean enabled = true, visible = true;
    private OnPreferenceChangeListener changeListener;
    private OnPreferenceClickListener clickListener;
    SharedPreferences prefs;

    public Preference(Context context) { this.context = context; }

    public Context getContext() { return context; }
    public String getKey() { return key; }
    public void setKey(String key) { this.key = key; }
    public CharSequence getTitle() { return title; }
    public void setTitle(CharSequence t) { title = t; }
    public void setTitle(int resId) {}
    public CharSequence getSummary() { return summary; }
    public void setSummary(CharSequence s) { summary = s; }
    public void setSummary(int resId) {}
    public void setDefaultValue(Object v) { defaultValue = v; }
    public Object getDefaultValue() { return defaultValue; }
    public boolean isEnabled() { return enabled; }
    public void setEnabled(boolean e) { enabled = e; }
    public boolean isVisible() { return visible; }
    public void setVisible(boolean v) { visible = v; }
    public void setIconSpaceReserved(boolean r) {}
    public void setPersistent(boolean p) {}
    public void setOrder(int o) {}
    public void setDependency(String key) {}
    public OnPreferenceChangeListener getOnPreferenceChangeListener() { return changeListener; }
    public void setOnPreferenceChangeListener(OnPreferenceChangeListener l) { changeListener = l; }
    public void setOnPreferenceClickListener(OnPreferenceClickListener l) { clickListener = l; }
    public boolean callChangeListener(Object v) { return changeListener == null || changeListener.onPreferenceChange(this, v); }
    public SharedPreferences getSharedPreferences() { return prefs; }

    /** What kind of control the app should draw, and its current value. */
    String kind() { return "info"; }
    Object current() { return null; }
    /** Stores a value the person picked, unless the extension turns it down. */
    boolean change(Object v) {
        if (!callChangeListener(v)) return false;
        if (prefs != null && key != null) store(prefs.edit(), v).apply();
        apply(v);
        return true;
    }
    SharedPreferences.Editor store(SharedPreferences.Editor e, Object v) { return e; }
    void apply(Object v) {}
    void click() { if (clickListener != null) clickListener.onPreferenceClick(this); }

    JSONObject describe() {
        JSONObject o = new JSONObject();
        o.put("kind", kind());
        o.put("key", key == null ? JSONObject.NULL : key);
        o.put("title", title == null ? "" : title.toString());
        o.put("summary", summary == null ? "" : summary.toString());
        o.put("enabled", enabled);
        Object cur = current();
        o.put("value", cur == null ? JSONObject.NULL : cur instanceof java.util.Set ? new org.json.JSONArray((java.util.Set<?>) cur) : cur);
        return o;
    }

    static org.json.JSONArray texts(CharSequence[] list) {
        org.json.JSONArray a = new org.json.JSONArray();
        if (list != null) for (CharSequence c : list) a.put(c.toString());
        return a;
    }
}
