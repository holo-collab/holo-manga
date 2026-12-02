package android.graphics;

import java.awt.Font;
import java.io.File;

/** A font. Holds a Java font at size 1; a Paint sizes it. */
public class Typeface {
    public static final int NORMAL = 0, BOLD = 1, ITALIC = 2, BOLD_ITALIC = 3;
    private final Font font;

    private Typeface(Font font) { this.font = font; }

    public static final Typeface DEFAULT = new Typeface(new Font(Font.SANS_SERIF, Font.PLAIN, 1));
    public static final Typeface DEFAULT_BOLD = new Typeface(new Font(Font.SANS_SERIF, Font.BOLD, 1));
    public static final Typeface SANS_SERIF = DEFAULT;
    public static final Typeface SERIF = new Typeface(new Font(Font.SERIF, Font.PLAIN, 1));
    public static final Typeface MONOSPACE = new Typeface(new Font(Font.MONOSPACED, Font.PLAIN, 1));

    private static int awtStyle(int style) { return ((style & BOLD) != 0 ? Font.BOLD : 0) | ((style & ITALIC) != 0 ? Font.ITALIC : 0); }

    public static Typeface create(Typeface family, int style) { return new Typeface((family == null ? DEFAULT : family).font.deriveFont(awtStyle(style))); }
    public static Typeface create(String family, int style) { return new Typeface(new Font(family == null ? Font.SANS_SERIF : family, awtStyle(style), 1)); }
    public static Typeface defaultFromStyle(int style) { return create(DEFAULT, style); }

    public static Typeface createFromFile(File file) {
        try {
            return new Typeface(Font.createFont(Font.TRUETYPE_FONT, file).deriveFont(1f));
        } catch (Exception e) {
            throw new RuntimeException("Font asset not found " + file, e);
        }
    }
    public static Typeface createFromFile(String path) { return createFromFile(new File(path)); }

    public int getStyle() { return (font.isBold() ? BOLD : 0) | (font.isItalic() ? ITALIC : 0); }
    public final boolean isBold() { return font.isBold(); }
    public final boolean isItalic() { return font.isItalic(); }

    /** The Java font at [size] pixels. */
    public Font desktopFont(float size) { return font.deriveFont(size); }
}
