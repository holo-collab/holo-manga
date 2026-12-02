package android.graphics;

import java.awt.Font;
import java.awt.FontMetrics;
import java.awt.image.BufferedImage;

/** How to draw: colour, text size and font. Pictures and text are drawn with Java's own drawing. */
public class Paint {
    public static final int ANTI_ALIAS_FLAG = 1, FILTER_BITMAP_FLAG = 2, DITHER_FLAG = 4;
    public enum Style { FILL, STROKE, FILL_AND_STROKE }
    public enum Align { LEFT, CENTER, RIGHT }

    public static class FontMetrics {
        public float top, ascent, descent, bottom, leading;
    }

    private int color = 0xFF000000;
    private float textSize = 12f, strokeWidth;
    private Typeface typeface = Typeface.DEFAULT;
    private boolean antiAlias;
    private Style style = Style.FILL;
    private Align align = Align.LEFT;

    public Paint() {}
    public Paint(int flags) { antiAlias = (flags & ANTI_ALIAS_FLAG) != 0; }
    public Paint(Paint p) { set(p); }

    public void set(Paint p) {
        color = p.color; textSize = p.textSize; strokeWidth = p.strokeWidth; typeface = p.typeface;
        antiAlias = p.antiAlias; style = p.style; align = p.align;
    }

    public void setFilterBitmap(boolean f) {}
    public void setAntiAlias(boolean a) { antiAlias = a; }
    public boolean isAntiAlias() { return antiAlias; }
    public void setColor(int c) { color = c; }
    public int getColor() { return color; }
    public void setAlpha(int a) { color = (color & 0x00FFFFFF) | (a << 24); }
    public int getAlpha() { return color >>> 24; }
    public void setTextSize(float s) { if (s > 0) textSize = s; }
    public float getTextSize() { return textSize; }
    public Typeface setTypeface(Typeface t) { typeface = t == null ? Typeface.DEFAULT : t; return t; }
    public Typeface getTypeface() { return typeface; }
    public void setStyle(Style s) { style = s; }
    public Style getStyle() { return style; }
    public void setStrokeWidth(float w) { strokeWidth = w; }
    public float getStrokeWidth() { return strokeWidth; }
    public void setTextAlign(Align a) { align = a; }
    public Align getTextAlign() { return align; }

    /** The Java font this paint draws text with. */
    public Font desktopFont() { return typeface.desktopFont(textSize); }

    private static final java.awt.Graphics2D MEASURE = new BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB).createGraphics();

    private java.awt.FontMetrics metrics() {
        synchronized (MEASURE) { return MEASURE.getFontMetrics(desktopFont()); }
    }

    public boolean hasGlyph(String s) { return desktopFont().canDisplayUpTo(s) == -1; }
    public float measureText(String s) { return (float) desktopFont().getStringBounds(s, MEASURE.getFontRenderContext()).getWidth(); }
    public float measureText(CharSequence s, int start, int end) { return measureText(s.subSequence(start, end).toString()); }
    public float getFontSpacing() { java.awt.FontMetrics m = metrics(); return m.getHeight(); }

    public FontMetrics getFontMetrics() {
        FontMetrics out = new FontMetrics();
        getFontMetrics(out);
        return out;
    }
    public float getFontMetrics(FontMetrics out) {
        java.awt.FontMetrics m = metrics();
        // Android measures upwards as negative.
        out.ascent = -m.getAscent();
        out.descent = m.getDescent();
        out.top = -m.getMaxAscent();
        out.bottom = m.getMaxDescent();
        out.leading = m.getLeading();
        return out.descent - out.ascent + out.leading;
    }
}
