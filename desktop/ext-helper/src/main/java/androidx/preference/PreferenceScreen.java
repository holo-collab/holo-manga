package androidx.preference;

import android.content.SharedPreferences;

public class PreferenceScreen extends PreferenceGroup {
    public PreferenceScreen(android.content.Context c, SharedPreferences prefs) { super(c); this.prefs = prefs; }
    /** Passes a value the person picked to the setting with this key. */
    public boolean change(String key, Object value) {
        Preference p = findPreference(key);
        return p != null && p.change(value);
    }
}
