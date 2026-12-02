package android.graphics;

import javax.imageio.ImageIO;
import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.io.InputStream;

public final class BitmapFactory {
    public static class Options {
        public boolean inJustDecodeBounds, inMutable;
        public int outWidth, outHeight, inSampleSize = 1;
        public Bitmap.Config inPreferredConfig;
    }
    public static Bitmap decodeStream(InputStream in) {
        try {
            BufferedImage img = ImageIO.read(in);
            return img == null ? null : new Bitmap(img);
        } catch (Exception e) {
            return null;
        }
    }
    public static Bitmap decodeStream(InputStream in, Rect pad, Options o) { return decodeStream(in); }
    public static Bitmap decodeByteArray(byte[] data, int off, int len) { return decodeStream(new ByteArrayInputStream(data, off, len)); }
    public static Bitmap decodeByteArray(byte[] data, int off, int len, Options o) { return decodeByteArray(data, off, len); }
}
