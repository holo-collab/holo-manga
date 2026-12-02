package android.preference;
public final class PreferenceManager {
    public static android.content.SharedPreferences getDefaultSharedPreferences(android.content.Context c) {
        return holo.Prefs.open("app.holo.desktop_preferences");
    }
}
