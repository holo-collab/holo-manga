package holo;

import android.content.SharedPreferences;
import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.CopyOnWriteArrayList;

/** An extension's saved settings: one small JSON file per name, written whenever a change is applied. */
public final class Prefs implements SharedPreferences {
    private static final Map<String, Prefs> OPEN = new ConcurrentHashMap<>();
    private final File file;
    private final Map<String, Object> values = new ConcurrentHashMap<>();
    private final List<OnSharedPreferenceChangeListener> listeners = new CopyOnWriteArrayList<>();

    public static Prefs open(String name) { return OPEN.computeIfAbsent(name, Prefs::new); }

    private Prefs(String name) {
        File dir = new File(android.content.Context.dataDir(), "prefs");
        dir.mkdirs();
        file = new File(dir, name.replaceAll("[^A-Za-z0-9._-]", "_") + ".json");
        if (!file.exists()) return;
        try {
            JSONObject o = new JSONObject(Files.readString(file.toPath()));
            for (String k : o.keySet()) {
                JSONObject v = o.getJSONObject(k);
                String t = v.getString("t");
                switch (t) {
                    case "set": {
                        Set<String> s = new HashSet<>();
                        for (Object x : v.getJSONArray("v")) s.add(String.valueOf(x));
                        values.put(k, s);
                        break;
                    }
                    case "int": values.put(k, v.getInt("v")); break;
                    case "long": values.put(k, v.getLong("v")); break;
                    case "float": values.put(k, (float) v.getDouble("v")); break;
                    case "bool": values.put(k, v.getBoolean("v")); break;
                    default: values.put(k, v.getString("v"));
                }
            }
        } catch (Exception e) {
            System.err.println("W/Prefs: " + file + " unreadable, starting empty: " + e);
        }
    }

    private synchronized void save() {
        JSONObject o = new JSONObject();
        for (Map.Entry<String, Object> e : values.entrySet()) {
            Object v = e.getValue();
            String t = v instanceof Set ? "set" : v instanceof Integer ? "int" : v instanceof Long ? "long"
                : v instanceof Float ? "float" : v instanceof Boolean ? "bool" : "str";
            o.put(e.getKey(), new JSONObject().put("t", t).put("v", v instanceof Set ? new JSONArray((Set<?>) v) : v));
        }
        try {
            File tmp = new File(file.getPath() + ".tmp");
            Files.writeString(tmp.toPath(), o.toString(), StandardCharsets.UTF_8);
            Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } catch (Exception e) {
            System.err.println("E/Prefs: could not save " + file + ": " + e);
        }
    }

    @Override public Map<String, ?> getAll() { return new HashMap<>(values); }
    @Override public String getString(String k, String d) { Object v = values.get(k); return v instanceof String ? (String) v : d; }
    @SuppressWarnings("unchecked")
    @Override public Set<String> getStringSet(String k, Set<String> d) { Object v = values.get(k); return v instanceof Set ? new HashSet<>((Set<String>) v) : d; }
    @Override public int getInt(String k, int d) { Object v = values.get(k); return v instanceof Number ? ((Number) v).intValue() : d; }
    @Override public long getLong(String k, long d) { Object v = values.get(k); return v instanceof Number ? ((Number) v).longValue() : d; }
    @Override public float getFloat(String k, float d) { Object v = values.get(k); return v instanceof Number ? ((Number) v).floatValue() : d; }
    @Override public boolean getBoolean(String k, boolean d) { Object v = values.get(k); return v instanceof Boolean ? (Boolean) v : d; }
    @Override public boolean contains(String k) { return values.containsKey(k); }
    @Override public void registerOnSharedPreferenceChangeListener(OnSharedPreferenceChangeListener l) { listeners.add(l); }
    @Override public void unregisterOnSharedPreferenceChangeListener(OnSharedPreferenceChangeListener l) { listeners.remove(l); }

    @Override public Editor edit() {
        return new Editor() {
            private final Map<String, Object> put = new HashMap<>();
            private final Set<String> drop = new HashSet<>();
            private boolean clear;
            private Editor set(String k, Object v) { if (v == null) drop.add(k); else put.put(k, v); return this; }
            @Override public Editor putString(String k, String v) { return set(k, v); }
            @Override public Editor putStringSet(String k, Set<String> v) { return set(k, v == null ? null : new HashSet<>(v)); }
            @Override public Editor putInt(String k, int v) { return set(k, v); }
            @Override public Editor putLong(String k, long v) { return set(k, v); }
            @Override public Editor putFloat(String k, float v) { return set(k, v); }
            @Override public Editor putBoolean(String k, boolean v) { return set(k, v); }
            @Override public Editor remove(String k) { drop.add(k); return this; }
            @Override public Editor clear() { clear = true; return this; }
            @Override public boolean commit() {
                Set<String> changed = new HashSet<>(drop);
                changed.addAll(put.keySet());
                if (clear) { changed.addAll(values.keySet()); values.clear(); }
                for (String k : drop) values.remove(k);
                values.putAll(put);
                save();
                for (String k : changed) for (OnSharedPreferenceChangeListener l : listeners) l.onSharedPreferenceChanged(Prefs.this, k);
                return true;
            }
            @Override public void apply() { commit(); }
        };
    }
}
