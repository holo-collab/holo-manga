package android.text;

import java.awt.Font;
import java.awt.GraphicsEnvironment;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Phones draw characters their font lacks (Japanese, Korean, Chinese...) with another
 * font; Java's default fonts don't. This finds an installed font that has them.
 */
public final class FontFallback {
    private FontFallback() {}

    /** Fonts known to cover Asian scripts, tried before the rest, in this order. */
    private static final List<String> PREFERRED = List.of(
        "Noto Sans CJK", "Noto Sans JP", "Noto Sans KR", "Noto Sans SC", "Noto Sans TC", "Source Han Sans",
        "Yu Gothic", "Meiryo", "MS Gothic", "Malgun Gothic", "Microsoft YaHei", "Microsoft JhengHei", "SimSun",
        "Hiragino", "PingFang", "Apple SD Gothic", "Droid Sans Fallback", "WenQuanYi", "Noto Sans");

    /** [families] with the preferred ones first (in their order), then the others as they were. */
    public static List<String> order(List<String> families) {
        List<String> out = new ArrayList<>();
        for (String want : PREFERRED) for (String f : families) if (f.startsWith(want) && !out.contains(f)) out.add(f);
        for (String f : families) if (!out.contains(f)) out.add(f);
        return out;
    }

    /** The first of [fonts] that can draw [codePoint], or null. */
    public static Font pick(int codePoint, List<Font> fonts) {
        for (Font f : fonts) if (f.canDisplay(codePoint)) return f;
        return null;
    }

    private static volatile List<Font> installed;
    private static final Map<Character.UnicodeScript, Font> byScript = new ConcurrentHashMap<>();
    private static final Font NONE = new Font(Font.DIALOG, Font.PLAIN, 1);

    private static List<Font> installed() {
        if (installed == null) {
            List<Font> fonts = new ArrayList<>();
            try {
                for (String family : order(List.of(GraphicsEnvironment.getLocalGraphicsEnvironment().getAvailableFontFamilyNames())))
                    fonts.add(new Font(family, Font.PLAIN, 1));
            } catch (Throwable ignored) {
                // No fonts to list: characters the main font lacks stay as boxes.
            }
            installed = fonts;
        }
        return installed;
    }

    /** An installed font, at size 1, that can draw [codePoint]; null if none can. */
    public static Font forCodePoint(int codePoint) {
        Character.UnicodeScript script = Character.UnicodeScript.of(codePoint);
        Font cached = byScript.get(script);
        if (cached != null && cached.canDisplay(codePoint)) return cached == NONE ? null : cached;
        Font found = pick(codePoint, installed());
        if (cached == null) byScript.put(script, found == null ? NONE : found);
        return found;
    }
}
