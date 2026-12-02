package android.text.style;

import android.text.TextPaint;

/** A style on part of a text that changes how it is drawn. */
public abstract class CharacterStyle {
    public abstract void updateDrawState(TextPaint paint);
    public CharacterStyle getUnderlying() { return this; }
}
