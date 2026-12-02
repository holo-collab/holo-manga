package android.graphics;

import java.awt.Graphics2D;
import java.awt.RenderingHints;

public class Canvas {
    private final Graphics2D g;
    public Canvas(Bitmap b) {
        g = b.image.createGraphics();
        g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR);
    }
    public void drawBitmap(Bitmap b, Rect src, Rect dst, Paint p) {
        Rect s = src != null ? src : new Rect(0, 0, b.getWidth(), b.getHeight());
        g.drawImage(b.image, dst.left, dst.top, dst.right, dst.bottom, s.left, s.top, s.right, s.bottom, null);
    }
    public void drawBitmap(Bitmap b, float left, float top, Paint p) { g.drawImage(b.image, Math.round(left), Math.round(top), null); }
}
