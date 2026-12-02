package androidx.preference;

import android.content.SharedPreferences;

public class TwoStatePreference extends Preference {
    private boolean checked;
    public TwoStatePreference(android.content.Context c) { super(c); }
    public boolean isChecked() { return checked; }
    public void setChecked(boolean c) { checked = c; }
    public void setSummaryOn(CharSequence s) {}
    public void setSummaryOff(CharSequence s) {}
    @Override String kind() { return "switch"; }
    @Override Object current() {
        if (prefs != null && getKey() != null && prefs.contains(getKey())) return prefs.getBoolean(getKey(), false);
        return getDefaultValue() instanceof Boolean ? getDefaultValue() : checked;
    }
    @Override SharedPreferences.Editor store(SharedPreferences.Editor e, Object v) { return e.putBoolean(getKey(), (Boolean) v); }
    @Override void apply(Object v) { checked = (Boolean) v; }
}
