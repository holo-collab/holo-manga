package androidx.preference;

import android.content.SharedPreferences;
import org.json.JSONObject;

import java.util.HashSet;
import java.util.Set;

public class MultiSelectListPreference extends DialogPreference {
    private CharSequence[] entries, entryValues;
    private Set<String> values = new HashSet<>();
    public MultiSelectListPreference(android.content.Context c) { super(c); }
    public CharSequence[] getEntries() { return entries; }
    public void setEntries(CharSequence[] e) { entries = e; }
    public CharSequence[] getEntryValues() { return entryValues; }
    public void setEntryValues(CharSequence[] v) { entryValues = v; }
    public Set<String> getValues() { return values; }
    public void setValues(Set<String> v) { values = v; }
    @Override String kind() { return "multi"; }
    @Override Object current() {
        if (prefs != null && getKey() != null && prefs.contains(getKey())) return prefs.getStringSet(getKey(), new HashSet<>());
        return getDefaultValue() instanceof Set ? getDefaultValue() : values;
    }
    @SuppressWarnings("unchecked")
    @Override SharedPreferences.Editor store(SharedPreferences.Editor e, Object v) { return e.putStringSet(getKey(), (Set<String>) v); }
    @SuppressWarnings("unchecked")
    @Override void apply(Object v) { values = (Set<String>) v; }
    @Override JSONObject describe() { return super.describe().put("entries", texts(entries)).put("values", texts(entryValues)); }
}
