package androidx.preference;

import org.json.JSONArray;

import java.util.ArrayList;
import java.util.List;

public class PreferenceGroup extends Preference {
    private final List<Preference> children = new ArrayList<>();
    public PreferenceGroup(android.content.Context c) { super(c); }
    public boolean addPreference(Preference p) {
        p.prefs = prefs;
        children.add(p);
        return true;
    }
    public boolean removePreference(Preference p) { return children.remove(p); }
    public int getPreferenceCount() { return children.size(); }
    public Preference getPreference(int i) { return children.get(i); }
    @SuppressWarnings("unchecked")
    public <T extends Preference> T findPreference(CharSequence key) {
        for (Preference p : children) {
            if (key.toString().equals(p.getKey())) return (T) p;
            if (p instanceof PreferenceGroup) { T t = ((PreferenceGroup) p).findPreference(key); if (t != null) return t; }
        }
        return null;
    }
    /** Every setting in order, groups opened up, for the app to draw. */
    public JSONArray describeAll() {
        JSONArray out = new JSONArray();
        for (Preference p : children) {
            if (!p.isVisible()) continue;
            out.put(p.describe());
            if (p instanceof PreferenceGroup) for (Object o : ((PreferenceGroup) p).describeAll()) out.put(o);
        }
        return out;
    }
    @Override String kind() { return "group"; }
}
