package android.graphics;

import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.geom.AffineTransform;
import java.util.ArrayDeque;

public class Canvas {
    private final Graphics2D g;
    private final Bitmap bitmap;
    private final ArrayDeque<AffineTransform> saved = new ArrayDeque<>();

    public Canvas(Bitmap b) {
        bitmap = b;
        g = b.image.createGraphics();
        g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR);
    }

    /** Java's drawing surface for this canvas. */
    public Graphics2D desktopGraphics() { return g; }

    public int getWidth() { return bitmap.getWidth(); }
    public int getHeight() { return bitmap.getHeight(); }

    public int save() { saved.push(g.getTransform()); return saved.size(); }
    public void restore() { if (!saved.isEmpty()) g.setTransform(saved.pop()); }
    public void translate(float dx, float dy) { g.translate(dx, dy); }
    public void rotate(float degrees) { g.rotate(Math.toRadians(degrees)); }
    public void rotate(float degrees, float px, float py) { g.rotate(Math.toRadians(degrees), px, py); }
    public void scale(float sx, float sy) { g.scale(sx, sy); }

    public void drawColor(int color) {
        AffineTransform t = g.getTransform();
        g.setTransform(new AffineTransform());
        g.setComposite(java.awt.AlphaComposite.Src);
        g.setColor(new java.awt.Color(color, true));
        g.fillRect(0, 0, bitmap.getWidth(), bitmap.getHeight());
        g.setComposite(java.awt.AlphaComposite.SrcOver);
        g.setTransform(t);
    }

    public void drawBitmap(Bitmap b, Rect src, Rect dst, Paint p) {
        Rect s = src != null ? src : new Rect(0, 0, b.getWidth(), b.getHeight());
        g.drawImage(b.image, dst.left, dst.top, dst.right, dst.bottom, s.left, s.top, s.right, s.bottom, null);
    }
    public void drawBitmap(Bitmap b, float left, float top, Paint p) { g.drawImage(b.image, Math.round(left), Math.round(top), null); }

    public void drawRect(float left, float top, float right, float bottom, Paint p) {
        g.setColor(new java.awt.Color(p.getColor(), true));
        java.awt.geom.Rectangle2D r = new java.awt.geom.Rectangle2D.Float(left, top, right - left, bottom - top);
        if (p.getStyle() == Paint.Style.STROKE) g.draw(r); else g.fill(r);
    }
    public void drawRect(Rect r, Paint p) { drawRect(r.left, r.top, r.right, r.bottom, p); }

    public void drawText(String text, float x, float y, Paint p) {
        g.setFont(p.desktopFont());
        g.setColor(new java.awt.Color(p.getColor(), true));
        g.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING, p.isAntiAlias() ? RenderingHints.VALUE_TEXT_ANTIALIAS_ON : RenderingHints.VALUE_TEXT_ANTIALIAS_OFF);
        float w = p.measureText(text);
        float at = p.getTextAlign() == Paint.Align.CENTER ? x - w / 2 : p.getTextAlign() == Paint.Align.RIGHT ? x - w : x;
        g.drawString(text, at, y);
    }
}
