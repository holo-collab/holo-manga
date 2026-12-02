package android.graphics;

public class Color {
    public static final int BLACK = 0xFF000000, DKGRAY = 0xFF444444, GRAY = 0xFF888888, LTGRAY = 0xFFCCCCCC, WHITE = 0xFFFFFFFF,
        RED = 0xFFFF0000, GREEN = 0xFF00FF00, BLUE = 0xFF0000FF, YELLOW = 0xFFFFFF00, CYAN = 0xFF00FFFF, MAGENTA = 0xFFFF00FF, TRANSPARENT = 0;
    public static int alpha(int c) { return c >>> 24; }
    public static int red(int c) { return (c >> 16) & 0xFF; }
    public static int green(int c) { return (c >> 8) & 0xFF; }
    public static int blue(int c) { return c & 0xFF; }
    public static int rgb(int r, int g, int b) { return argb(255, r, g, b); }
    public static int argb(int a, int r, int g, int b) { return (a << 24) | (r << 16) | (g << 8) | b; }
    /** "#RRGGBB" or "#AARRGGBB". */
    public static int parseColor(String s) {
        if (s.startsWith("#")) {
            long v = Long.parseLong(s.substring(1), 16);
            if (s.length() == 7) v |= 0xFF000000L;
            else if (s.length() != 9) throw new IllegalArgumentException("Unknown color");
            return (int) v;
        }
        switch (s.toLowerCase()) {
            case "black": return BLACK; case "white": return WHITE; case "red": return RED; case "green": return GREEN;
            case "blue": return BLUE; case "gray": case "grey": return GRAY; case "transparent": return TRANSPARENT;
            default: throw new IllegalArgumentException("Unknown color");
        }
    }
}
