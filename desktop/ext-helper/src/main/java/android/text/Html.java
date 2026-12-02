package android.text;

import org.jsoup.Jsoup;
import org.jsoup.nodes.Element;
import org.jsoup.nodes.Node;
import org.jsoup.nodes.TextNode;
import java.util.Set;

/** HTML to plain text (and back to escaped text), as extensions use it to clean up titles and stories. */
public class Html {
    public static final int FROM_HTML_MODE_LEGACY = 0, FROM_HTML_MODE_COMPACT = 63,
        FROM_HTML_SEPARATOR_LINE_BREAK_PARAGRAPH = 1, TO_HTML_PARAGRAPH_LINES_CONSECUTIVE = 0;

    private static final Set<String> BLOCKS = Set.of("p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "ul", "ol", "blockquote");

    @Deprecated public static Spanned fromHtml(String source) { return fromHtml(source, FROM_HTML_MODE_LEGACY); }

    public static Spanned fromHtml(String source, int flags) {
        StringBuilder out = new StringBuilder();
        String gap = (flags & FROM_HTML_SEPARATOR_LINE_BREAK_PARAGRAPH) != 0 ? "\n" : "\n\n";
        walk(Jsoup.parseBodyFragment(source == null ? "" : source).body(), out, gap);
        return new SpannableString(out.toString());
    }

    private static void endLine(StringBuilder out, String gap) {
        if (out.length() == 0) return;
        int have = 0;
        for (int i = out.length() - 1; i >= 0 && out.charAt(i) == '\n'; i--) have++;
        for (int i = have; i < gap.length(); i++) out.append('\n');
    }

    private static void walk(Node node, StringBuilder out, String gap) {
        for (Node child : node.childNodes()) {
            if (child instanceof TextNode) {
                String t = ((TextNode) child).text();
                if (out.length() == 0 || out.charAt(out.length() - 1) == '\n') t = t.replaceFirst("^ +", "");
                out.append(t);
            } else if (child instanceof Element) {
                String tag = ((Element) child).normalName();
                if (tag.equals("br")) { out.append('\n'); continue; }
                boolean block = BLOCKS.contains(tag);
                if (block) endLine(out, gap);
                walk(child, out, gap);
                if (block) endLine(out, gap);
            }
        }
    }

    public static String escapeHtml(CharSequence text) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '<') out.append("&lt;");
            else if (c == '>') out.append("&gt;");
            else if (c == '&') out.append("&amp;");
            else if (Character.isHighSurrogate(c) && i + 1 < text.length()) { out.append("&#").append(Character.toCodePoint(c, text.charAt(++i))).append(';'); }
            else if (c > 0x7E || c < ' ') out.append("&#").append((int) c).append(';');
            else if (c == ' ' && i + 1 < text.length() && text.charAt(i + 1) == ' ') out.append("&nbsp;");
            else out.append(c);
        }
        return out.toString();
    }
}
