package androidx.preference;

import android.content.SharedPreferences;
import org.json.JSONObject;

public class ListPreference extends DialogPreference {
    private CharSequence[] entries, entryValues;
    private String value;
    public ListPreference(android.content.Context c) { super(c); }
    public CharSequence[] getEntries() { return entries; }
    public void setEntries(CharSequence[] e) { entries = e; }
    public void setEntries(int resId) {}
    public CharSequence[] getEntryValues() { return entryValues; }
    public void setEntryValues(CharSequence[] v) { entryValues = v; }
    public void setEntryValues(int resId) {}
    public String getValue() { return value; }
    public void setValue(String v) { value = v; }
    public void setValueIndex(int i) { if (entryValues != null) value = entryValues[i].toString(); }
    public int findIndexOfValue(String v) {
        if (entryValues != null && v != null) for (int i = 0; i < entryValues.length; i++) if (v.contentEquals(entryValues[i])) return i;
        return -1;
    }
    public CharSequence getEntry() {
        int i = findIndexOfValue(String.valueOf(current()));
        return i >= 0 && entries != null ? entries[i] : null;
    }
    @Override String kind() { return "list"; }
    @Override Object current() {
        if (prefs != null && getKey() != null && prefs.contains(getKey())) return prefs.getString(getKey(), "");
        return value != null ? value : getDefaultValue();
    }
    @Override SharedPreferences.Editor store(SharedPreferences.Editor e, Object v) { return e.putString(getKey(), String.valueOf(v)); }
    @Override void apply(Object v) { value = String.valueOf(v); }
    @Override JSONObject describe() { return super.describe().put("entries", texts(entries)).put("values", texts(entryValues)); }
}
