package android.text;

import android.graphics.Paint;

public class TextPaint extends Paint {
    public int bgColor, baselineShift, linkColor;
    public int[] drawableState;
    public float density = 1f;

    public TextPaint() {}
    public TextPaint(int flags) { super(flags); }
    public TextPaint(Paint p) {
        super(p);
        if (p instanceof TextPaint) {
            TextPaint t = (TextPaint) p;
            bgColor = t.bgColor; baselineShift = t.baselineShift; linkColor = t.linkColor; drawableState = t.drawableState; density = t.density;
        }
    }
    public void set(TextPaint p) { super.set(p); bgColor = p.bgColor; baselineShift = p.baselineShift; linkColor = p.linkColor; drawableState = p.drawableState; density = p.density; }
}
