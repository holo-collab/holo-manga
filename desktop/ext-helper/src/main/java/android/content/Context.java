package android.content;

import java.io.File;

/** The one "app" the extensions see. Folders live under the helper's data folder. */
public abstract class Context {
    public static final int MODE_PRIVATE = 0;

    public static File dataDir() {
        File d = new File(System.getProperty("holo.data", "holo-data"));
        d.mkdirs();
        return d;
    }

    public SharedPreferences getSharedPreferences(String name, int mode) { return holo.Prefs.open(name); }
    public String getPackageName() { return "app.holo.desktop"; }
    public File getCacheDir() { File f = new File(dataDir(), "cache"); f.mkdirs(); return f; }
    public File getFilesDir() { File f = new File(dataDir(), "files"); f.mkdirs(); return f; }
    public Context getApplicationContext() { return this; }
    public Object getSystemService(String name) { return null; }
    public void startActivity(Intent intent) { throw new ActivityNotFoundException("No screens on desktop"); }
}
