package androidx.preference;
public class DialogPreference extends Preference {
    private CharSequence dialogTitle, dialogMessage;
    public DialogPreference(android.content.Context c) { super(c); }
    public CharSequence getDialogTitle() { return dialogTitle; }
    public void setDialogTitle(CharSequence t) { dialogTitle = t; }
    public CharSequence getDialogMessage() { return dialogMessage; }
    public void setDialogMessage(CharSequence m) { dialogMessage = m; }
    public void setPositiveButtonText(CharSequence t) {}
    public void setNegativeButtonText(CharSequence t) {}
}
