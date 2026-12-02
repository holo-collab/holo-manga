package android.graphics;

import javax.imageio.ImageIO;
import java.awt.image.BufferedImage;
import java.io.OutputStream;

/** A picture in memory, for extensions that cut scrambled pages apart and put them back together. */
public final class Bitmap {
    public enum Config { ARGB_8888, RGB_565, ALPHA_8 }
    public enum CompressFormat { JPEG, PNG, WEBP, WEBP_LOSSY, WEBP_LOSSLESS }

    final BufferedImage image;
    Bitmap(BufferedImage image) { this.image = image; }

    public static Bitmap createBitmap(int w, int h, Config c) { return new Bitmap(new BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB)); }
    public static Bitmap createBitmap(Bitmap src, int x, int y, int w, int h) {
        BufferedImage out = new BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB);
        out.getGraphics().drawImage(src.image.getSubimage(x, y, w, h), 0, 0, null);
        return new Bitmap(out);
    }
    public int getWidth() { return image.getWidth(); }
    public int getHeight() { return image.getHeight(); }
    public int getPixel(int x, int y) { return image.getRGB(x, y); }
    public void setPixel(int x, int y, int c) { image.setRGB(x, y, c); }
    public void getPixels(int[] out, int offset, int stride, int x, int y, int w, int h) { image.getRGB(x, y, w, h, out, offset, stride); }
    public void setPixels(int[] in, int offset, int stride, int x, int y, int w, int h) { image.setRGB(x, y, w, h, in, offset, stride); }
    public Config getConfig() { return Config.ARGB_8888; }
    public boolean isRecycled() { return false; }
    public void recycle() {}

    /** PNG stays PNG; everything else is written as JPEG, which the app decodes either way. */
    public boolean compress(CompressFormat f, int quality, OutputStream out) {
        try {
            if (f == CompressFormat.PNG) return ImageIO.write(image, "png", out);
            BufferedImage rgb = new BufferedImage(image.getWidth(), image.getHeight(), BufferedImage.TYPE_INT_RGB);
            rgb.getGraphics().drawImage(image, 0, 0, null);
            return ImageIO.write(rgb, "jpg", out);
        } catch (java.io.IOException e) {
            return false;
        }
    }
}
