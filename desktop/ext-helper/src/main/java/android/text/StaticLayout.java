package android.text;

import android.text.style.CharacterStyle;
import android.text.style.MetricAffectingSpan;
import java.awt.Font;
import java.awt.font.FontRenderContext;
import java.awt.font.LineBreakMeasurer;
import java.awt.font.TextAttribute;
import java.awt.font.TextLayout;
import java.text.AttributedString;
import java.util.ArrayList;
import java.util.List;

/** Text wrapped to a width once, then drawn. Styles on the text (fonts, colours) are kept. */
public class StaticLayout extends Layout {
    private static final FontRenderContext FRC = new FontRenderContext(null, true, true);

    public StaticLayout(CharSequence source, TextPaint paint, int width, Alignment align, float spacingMult, float spacingAdd, boolean includePad) {
        this(source, 0, source.length(), paint, width, align, spacingMult, spacingAdd, includePad);
    }

    public StaticLayout(CharSequence source, int start, int end, TextPaint paint, int width, Alignment align, float spacingMult, float spacingAdd, boolean includePad) {
        super(source, paint, width, align, lay(source, start, end, paint, width, spacingMult, spacingAdd));
    }

    private static List<Line> lay(CharSequence source, int start, int end, TextPaint paint, int width, float mult, float add) {
        List<Line> out = new ArrayList<>();
        android.graphics.Paint.FontMetrics fm = paint.getFontMetrics();
        float y = 0;
        int at = start;
        while (true) {
            int nl = indexOf(source, '\n', at, end);
            int stop = nl < 0 ? end : nl;
            if (stop == at) {
                float h = (fm.descent - fm.ascent) * mult + add;
                out.add(new Line(null, y, y - fm.ascent, y + h));
                y += h;
            } else {
                LineBreakMeasurer lbm = new LineBreakMeasurer(styled(source, at, stop, paint).getIterator(), FRC);
                while (lbm.getPosition() < stop - at) {
                    TextLayout tl = lbm.nextLayout(Math.max(1, width));
                    float h = (tl.getAscent() + tl.getDescent()) * mult + add;
                    out.add(new Line(tl, y, y + tl.getAscent(), y + h));
                    y += h;
                }
            }
            if (nl < 0) break;
            at = nl + 1;
        }
        return out;
    }

    private static int indexOf(CharSequence s, char c, int from, int to) {
        for (int i = from; i < to; i++) if (s.charAt(i) == c) return i;
        return -1;
    }

    /** [start, end) of [source] with each part's font and colour, as the paint and the text's styles make them. */
    private static AttributedString styled(CharSequence source, int start, int end, TextPaint paint) {
        AttributedString out = new AttributedString(source.subSequence(start, end).toString());
        out.addAttribute(TextAttribute.FONT, paint.desktopFont());
        out.addAttribute(TextAttribute.FOREGROUND, new java.awt.Color(paint.getColor(), true));
        if (source instanceof Spanned) {
            Spanned sp = (Spanned) source;
            for (CharacterStyle style : sp.getSpans(start, end, CharacterStyle.class)) {
                int s = Math.max(start, sp.getSpanStart(style)) - start, e = Math.min(end, sp.getSpanEnd(style)) - start;
                if (s >= e) continue;
                TextPaint p = new TextPaint(paint);
                if (style instanceof MetricAffectingSpan) ((MetricAffectingSpan) style).updateMeasureState(p);
                style.updateDrawState(p);
                Font f = p.desktopFont();
                out.addAttribute(TextAttribute.FONT, f, s, e);
                out.addAttribute(TextAttribute.FOREGROUND, new java.awt.Color(p.getColor(), true), s, e);
            }
        }
        fillGaps(out, source, start, end);
        return out;
    }

    /** Gives characters their font can't draw an installed font that can, as phones do. */
    private static void fillGaps(AttributedString text, CharSequence source, int start, int end) {
        java.text.AttributedCharacterIterator it = text.getIterator();
        int i = 0;
        while (i < end - start) {
            int cp = Character.codePointAt(source, start + i);
            int n = Character.charCount(cp);
            it.setIndex(i);
            Font f = (Font) it.getAttribute(TextAttribute.FONT);
            if (f != null && !f.canDisplay(cp) && !Character.isWhitespace(cp)) {
                Font other = FontFallback.forCodePoint(cp);
                if (other != null) text.addAttribute(TextAttribute.FONT, other.deriveFont(f.getStyle(), f.getSize2D()), i, i + n);
            }
            i += n;
        }
    }

    public static final class Builder {
        private final CharSequence source;
        private final int start, end, width;
        private final TextPaint paint;
        private Alignment align = Alignment.ALIGN_NORMAL;
        private float mult = 1f, add = 0f;
        private boolean includePad = true;

        private Builder(CharSequence source, int start, int end, TextPaint paint, int width) {
            this.source = source; this.start = start; this.end = end; this.paint = paint; this.width = width;
        }
        public static Builder obtain(CharSequence source, int start, int end, TextPaint paint, int width) { return new Builder(source, start, end, paint, width); }
        public Builder setAlignment(Alignment a) { align = a; return this; }
        public Builder setLineSpacing(float spacingAdd, float spacingMult) { add = spacingAdd; mult = spacingMult; return this; }
        public Builder setIncludePad(boolean v) { includePad = v; return this; }
        public Builder setBreakStrategy(int v) { return this; }
        public Builder setHyphenationFrequency(int v) { return this; }
        public Builder setMaxLines(int v) { return this; }
        public Builder setJustificationMode(int v) { return this; }
        public Builder setUseLineSpacingFromFallbacks(boolean v) { return this; }
        public Builder setText(CharSequence v) { return new Builder(v, 0, v.length(), paint, width).setAlignment(align).setLineSpacing(add, mult); }
        public StaticLayout build() { return new StaticLayout(source, start, end, paint, width, align, mult, add, includePad); }
    }
}
