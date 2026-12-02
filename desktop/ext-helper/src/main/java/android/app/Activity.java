package android.app;

import android.os.Bundle;

/** Extensions ship a link-opening screen; it never runs on desktop. */
public class Activity extends android.view.ContextThemeWrapper {
    protected void onCreate(Bundle state) {}
    public android.content.Intent getIntent() { return new android.content.Intent(); }
    public void finish() {}
}
