package android.widget;

import android.text.TextWatcher;

public class TextView extends android.view.View {
    private CharSequence error;
    private CharSequence text = "";
    public void addTextChangedListener(TextWatcher w) {}
    public CharSequence getError() { return error; }
    public void setError(CharSequence e) { error = e; }
    public void setInputType(int t) {}
    public CharSequence getText() { return text; }
    public void setText(CharSequence t) { text = t; }
    public void setHint(CharSequence h) {}
    public void setHorizontallyScrolling(boolean on) {}
}
