package android.text;

import android.graphics.Canvas;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.font.TextLayout;
import java.util.List;

/** Text laid out in lines for a width. Lines are Java TextLayouts, drawn at their baselines. */
public abstract class Layout {
    public enum Alignment { ALIGN_NORMAL, ALIGN_OPPOSITE, ALIGN_CENTER }

    static final class Line {
        final TextLayout text; // null for an empty line
        final float top, baseline, bottom;
        Line(TextLayout text, float top, float baseline, float bottom) { this.text = text; this.top = top; this.baseline = baseline; this.bottom = bottom; }
        float width() { return text == null ? 0 : text.getAdvance(); }
    }

    private final CharSequence source;
    private final TextPaint paint;
    private final int width;
    private final Alignment align;
    final List<Line> lines;

    Layout(CharSequence source, TextPaint paint, int width, Alignment align, List<Line> lines) {
        this.source = source; this.paint = paint; this.width = width; this.align = align == null ? Alignment.ALIGN_NORMAL : align; this.lines = lines;
    }

    public final CharSequence getText() { return source; }
    public final TextPaint getPaint() { return paint; }
    public final int getWidth() { return width; }
    public final Alignment getAlignment() { return align; }
    public int getLineCount() { return lines.size(); }
    public int getHeight() { return lines.isEmpty() ? 0 : (int) Math.ceil(lines.get(lines.size() - 1).bottom); }
    public int getLineTop(int line) { return line >= lines.size() ? getHeight() : Math.round(lines.get(line).top); }
    public int getLineBottom(int line) { return Math.round(lines.get(line).bottom); }
    public int getLineBaseline(int line) { return Math.round(lines.get(line).baseline); }
    public float getLineWidth(int line) { return lines.get(line).width(); }
    public float getLineLeft(int line) { return offset(lines.get(line)); }
    public float getLineRight(int line) { return offset(lines.get(line)) + lines.get(line).width(); }

    private float offset(Line l) {
        switch (align) {
            case ALIGN_CENTER: return (width - l.width()) / 2;
            case ALIGN_OPPOSITE: return width - l.width();
            default: return 0;
        }
    }

    public void draw(Canvas canvas) {
        Graphics2D g = canvas.desktopGraphics();
        g.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING, paint.isAntiAlias() ? RenderingHints.VALUE_TEXT_ANTIALIAS_ON : RenderingHints.VALUE_TEXT_ANTIALIAS_OFF);
        g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, paint.isAntiAlias() ? RenderingHints.VALUE_ANTIALIAS_ON : RenderingHints.VALUE_ANTIALIAS_OFF);
        g.setColor(new java.awt.Color(paint.getColor(), true));
        for (Line l : lines) if (l.text != null) l.text.draw(g, offset(l), l.baseline);
    }
}
