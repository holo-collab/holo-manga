package androidx.preference;

import android.content.SharedPreferences;
import android.widget.EditText;

public class EditTextPreference extends DialogPreference {
    public interface OnBindEditTextListener { void onBindEditText(EditText editText); }
    private String text;
    private OnBindEditTextListener bind;
    public EditTextPreference(android.content.Context c) { super(c); }
    public String getText() { return text; }
    public void setText(String t) { text = t; }
    public void setOnBindEditTextListener(OnBindEditTextListener l) { bind = l; }
    public OnBindEditTextListener getOnBindEditTextListener() { return bind; }
    @Override String kind() { return "text"; }
    @Override Object current() {
        if (prefs != null && getKey() != null && prefs.contains(getKey())) return prefs.getString(getKey(), "");
        return text != null ? text : getDefaultValue();
    }
    @Override SharedPreferences.Editor store(SharedPreferences.Editor e, Object v) { return e.putString(getKey(), String.valueOf(v)); }
    @Override void apply(Object v) { text = String.valueOf(v); }
}
