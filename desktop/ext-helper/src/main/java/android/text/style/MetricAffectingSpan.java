package android.text.style;

import android.text.TextPaint;

/** A style that also changes the size of the text, such as its font. */
public abstract class MetricAffectingSpan extends CharacterStyle {
    public abstract void updateMeasureState(TextPaint paint);
}
