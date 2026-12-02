package android.text;

import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.List;

/** Text with styles marked on parts of it. */
public class SpannableString implements Spannable {
    private static final class Mark { final Object what; final int start, end, flags; Mark(Object w, int s, int e, int f) { what = w; start = s; end = e; flags = f; } }
    private final String text;
    private final List<Mark> marks = new ArrayList<>();

    public SpannableString(CharSequence source) {
        text = source.toString();
        if (source instanceof Spanned) {
            Spanned sp = (Spanned) source;
            for (Object o : sp.getSpans(0, source.length(), Object.class)) marks.add(new Mark(o, sp.getSpanStart(o), sp.getSpanEnd(o), sp.getSpanFlags(o)));
        }
    }
    public static SpannableString valueOf(CharSequence s) { return s instanceof SpannableString ? (SpannableString) s : new SpannableString(s); }

    @Override public void setSpan(Object what, int start, int end, int flags) {
        if (start < 0 || end > text.length() || start > end) throw new IndexOutOfBoundsException("setSpan (" + start + " ... " + end + ") ends beyond length " + text.length());
        removeSpan(what);
        marks.add(new Mark(what, start, end, flags));
    }
    @Override public void removeSpan(Object what) { marks.removeIf(m -> m.what == what); }

    @SuppressWarnings("unchecked")
    @Override public <T> T[] getSpans(int start, int end, Class<T> type) {
        List<T> out = new ArrayList<>();
        for (Mark m : marks) if (type.isInstance(m.what) && touches(m, start, end)) out.add((T) m.what);
        return out.toArray((T[]) Array.newInstance(type, 0));
    }
    /** Overlaps [start, end); an empty mark or an empty range only has to sit inside the other. */
    private static boolean touches(Mark m, int start, int end) {
        if (m.start == m.end || start == end) return m.start <= end && m.end >= start;
        return m.start < end && m.end > start;
    }

    private Mark find(Object o) { for (Mark m : marks) if (m.what == o) return m; return null; }
    @Override public int getSpanStart(Object o) { Mark m = find(o); return m == null ? -1 : m.start; }
    @Override public int getSpanEnd(Object o) { Mark m = find(o); return m == null ? -1 : m.end; }
    @Override public int getSpanFlags(Object o) { Mark m = find(o); return m == null ? 0 : m.flags; }
    @Override public int nextSpanTransition(int start, int limit, Class type) {
        int next = limit;
        for (Mark m : marks) {
            if (type != null && !type.isInstance(m.what)) continue;
            if (m.start > start && m.start < next) next = m.start;
            if (m.end > start && m.end < next) next = m.end;
        }
        return next;
    }

    @Override public int length() { return text.length(); }
    @Override public char charAt(int i) { return text.charAt(i); }
    @Override public CharSequence subSequence(int s, int e) { return text.substring(s, e); }
    @Override public String toString() { return text; }
}
